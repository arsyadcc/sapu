use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};
use std::{fmt, io};

use async_channel::{Receiver, Sender};
use serde::de::DeserializeOwned;

use crate::{Analysis, Os, Request, Status};

/// The upstream cleanup engine, run as a child process.
///
/// It has no terminal and no input, so it never prompts, and anything that needs administrator
/// rights is skipped.
#[derive(Clone, Debug)]
pub struct Engine {
    root: PathBuf,
    os: Os,
    /// Everything started by this engine or its clones, for [`Engine::stop_all`].
    started: Arc<Mutex<Vec<Weak<Process>>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Missing(PathBuf),
    Start(String),
    /// The engine failed; holds the end of its output.
    Failed(String),
    Unreadable(String),
    /// Sapu stopped the engine on request.
    Stopped,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Missing(path) => {
                write!(f, "The cleanup engine was not found at {}. Reinstall Sapu.", path.display())
            }
            Error::Start(reason) => write!(f, "The cleanup engine could not start: {reason}"),
            Error::Failed(output) => write!(f, "The cleanup engine failed.\n{output}"),
            Error::Unreadable(reason) => write!(f, "The engine's answer could not be read: {reason}"),
            Error::Stopped => write!(f, "Stopped"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Line(String),
    /// Always the last event, and sent only once the engine has really exited.
    Finished(Result<(), Error>),
}

/// A clean or preview in progress. Dropping it stops the engine.
///
/// The fields are private on purpose: an `async move` block that names only one of them would
/// take just that one along and drop the rest, which would stop the engine at once.
pub struct Run {
    events: Receiver<Event>,
    stopper: Stopper,
}

/// One answer on its way. Dropping it stops the engine.
pub struct Fetch<T> {
    answer: Receiver<Result<T, Error>>,
    _run: Stopper,
}

impl<T> Fetch<T> {
    pub async fn answer(self) -> Result<T, Error> {
        self.answer.recv().await.unwrap_or(Err(Error::Stopped))
    }
}

impl Run {
    /// The next event, or `None` after [`Event::Finished`].
    pub async fn next(&self) -> Option<Event> {
        self.events.recv().await.ok()
    }

    pub fn stopper(&self) -> Stopper {
        Stopper { process: self.stopper.process.clone(), on_drop: false }
    }
}

impl Engine {
    pub fn new(root: PathBuf, os: Os) -> Self {
        Engine { root, os, started: Arc::default() }
    }

    /// The engine shipped with this app. `SAPU_ENGINE` points a development build at another one.
    pub fn bundled() -> Self {
        let root = std::env::var_os("SAPU_ENGINE").map(PathBuf::from).unwrap_or_else(|| {
            let exe = std::env::current_exe().unwrap_or_default();
            let folder = exe.parent().map(PathBuf::from).unwrap_or_default();
            match Os::CURRENT {
                Os::MacOs => folder.join("../Resources/engine"),
                Os::Windows => folder.join("engine"),
                Os::Linux => folder.join("../lib/sapu/engine"),
            }
        });
        Engine::new(root, Os::CURRENT)
    }

    pub fn os(&self) -> Os {
        self.os
    }

    pub fn status(&self) -> Fetch<Status> {
        self.fetch(Request::Status)
    }

    pub fn analyze(&self, folder: PathBuf) -> Fetch<Analysis> {
        self.fetch(Request::Analyze(folder))
    }

    /// Lists what [`Engine::clean`] would remove. Deletes nothing.
    pub fn preview(&self) -> Result<Run, Error> {
        self.run(Request::Preview)
    }

    /// Deletes files. Call only after the user has seen a preview and confirmed.
    pub fn clean(&self) -> Result<Run, Error> {
        self.run(Request::Clean)
    }

    /// Stops everything still running and waits for it to exit, up to `patience`. For quitting:
    /// the engine has its own process group and would otherwise outlive the app.
    pub fn stop_all(&self, patience: Duration) {
        let started: Vec<_> = self.started.lock().unwrap().iter().filter_map(Weak::upgrade).collect();
        let deadline = Instant::now() + patience;
        while started.iter().any(|process| process.is_running()) && Instant::now() < deadline {
            started.iter().for_each(Process::stop);
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn spawn(&self, command: Command) -> io::Result<Arc<Process>> {
        let process = Process::spawn(command)?;
        let mut started = self.started.lock().unwrap();
        started.retain(|process| process.strong_count() > 0);
        started.push(Arc::downgrade(&process));
        Ok(process)
    }

    fn command(&self, request: &Request) -> Result<Command, Error> {
        let spec = self.os.command(&self.root, request);
        if !spec.needs.is_file() {
            return Err(Error::Missing(spec.needs));
        }
        let mut command = Command::new(&spec.program);
        command.args(&spec.args).envs(spec.env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null());
        if !self.os.extra_path().is_empty() {
            let inherited = std::env::var_os("PATH").unwrap_or_default();
            let folders = self.os.extra_path().iter().map(PathBuf::from);
            if let Ok(path) = std::env::join_paths(folders.chain(std::env::split_paths(&inherited))) {
                command.env("PATH", path);
            }
        }
        if let Some(home) = std::env::home_dir() {
            command.current_dir(home);
        }
        Ok(command)
    }

    fn run(&self, request: Request) -> Result<Run, Error> {
        let mut command = self.command(&request)?;
        let start = |error: io::Error| Error::Start(error.to_string());
        // One pipe for both streams keeps their lines in order.
        let (reader, writer) = io::pipe().map_err(start)?;
        command.stdout(writer.try_clone().map_err(start)?).stderr(writer);
        let process = self.spawn(command).map_err(start)?;
        let (sender, events) = async_channel::unbounded();
        let stopper = Stopper { process: process.clone(), on_drop: true };
        thread::spawn(move || {
            let tail = forward_lines(reader, &sender);
            let status = process.wait();
            let _ = sender.send_blocking(Event::Finished(process.outcome(status, tail)));
        });
        Ok(Run { events, stopper })
    }

    fn fetch<T: DeserializeOwned + Send + 'static>(&self, request: Request) -> Fetch<T> {
        let (sender, answer) = async_channel::bounded(1);
        let started = self.command(&request).and_then(|mut command| {
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            self.spawn(command).map_err(|error| Error::Start(error.to_string()))
        });
        let process = match started {
            Ok(process) => process,
            Err(error) => {
                let _ = sender.try_send(Err(error));
                return Fetch { answer, _run: Stopper { process: Arc::default(), on_drop: false } };
            }
        };
        let stopper = Stopper { process: process.clone(), on_drop: true };
        thread::spawn(move || {
            let (stdout, stderr) = process.take_output();
            // Both must be drained at once: a full pipe would block the engine.
            let errors = thread::spawn(move || read_all(stderr));
            let output = read_all(stdout);
            let errors = String::from_utf8_lossy(&errors.join().unwrap_or_default()).into_owned();
            let status = process.wait();
            let result = process.outcome(status, errors).and_then(|()| {
                serde_json::from_slice(&output).map_err(|error| Error::Unreadable(error.to_string()))
            });
            let _ = sender.send_blocking(result);
        });
        Fetch { answer, _run: stopper }
    }
}

fn read_all(source: Option<impl Read>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(mut source) = source {
        let _ = source.read_to_end(&mut bytes);
    }
    bytes
}

/// Sends every line and returns the last few, for an error message.
fn forward_lines(source: impl Read, sender: &Sender<Event>) -> String {
    let mut source = BufReader::new(source);
    let mut tail = std::collections::VecDeque::new();
    let mut bytes = Vec::new();
    while matches!(source.read_until(b'\n', &mut bytes), Ok(count) if count > 0) {
        let line = strip_escapes(String::from_utf8_lossy(&bytes).trim_end_matches(['\r', '\n']));
        bytes.clear();
        if tail.len() == 20 {
            tail.pop_front();
        }
        tail.push_back(line.clone());
        // Keep reading even when nobody listens, or the engine would block on a full pipe.
        let _ = sender.send_blocking(Event::Line(line));
    }
    Vec::from(tail).join("\n")
}

/// Removes ANSI escape sequences such as colors and cursor movement.
fn strip_escapes(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            clean.push(c);
        } else if chars.next_if_eq(&'[').is_some() {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    clean
}

/// Asks a running engine to stop. It may take a moment to finish its current step and clean up;
/// wait for [`Event::Finished`].
#[derive(Default)]
pub struct Stopper {
    process: Arc<Process>,
    on_drop: bool,
}

impl Stopper {
    pub fn stop(&self) {
        self.process.stop();
    }
}

impl Drop for Stopper {
    fn drop(&mut self) {
        if self.on_drop {
            self.stop();
        }
    }
}

#[derive(Debug, Default)]
struct Process {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// `None` once the process has exited and its id may belong to another one.
    child: Option<Child>,
    stopped: bool,
}

impl Process {
    fn spawn(mut command: Command) -> io::Result<Arc<Self>> {
        prepare(&mut command);
        let child = command.spawn()?;
        Ok(Arc::new(Process { state: Mutex::new(State { child: Some(child), stopped: false }) }))
    }

    fn is_running(&self) -> bool {
        self.state.lock().unwrap().child.is_some()
    }

    fn take_output(&self) -> (Option<impl Read + use<>>, Option<impl Read + Send + use<>>) {
        let mut state = self.state.lock().unwrap();
        let child = state.child.as_mut();
        child.map_or((None, None), |child| (child.stdout.take(), child.stderr.take()))
    }

    /// Waits for the exit without holding the lock, so that [`Process::stop`] keeps working.
    fn wait(&self) -> io::Result<ExitStatus> {
        loop {
            {
                let mut state = self.state.lock().unwrap();
                let Some(child) = state.child.as_mut() else {
                    return Err(io::Error::other("already waited for"));
                };
                if let Some(status) = child.try_wait()? {
                    state.child = None;
                    return Ok(status);
                }
            }
            thread::sleep(Duration::from_millis(15));
        }
    }

    fn outcome(&self, status: io::Result<ExitStatus>, output: String) -> Result<(), Error> {
        if self.state.lock().unwrap().stopped {
            return Err(Error::Stopped);
        }
        match status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(Error::Failed(format!("{output}\n({status})").trim().into())),
            Err(error) => Err(Error::Failed(error.to_string())),
        }
    }

    /// Signals the engine and its children, then again every second until it exits: a child that
    /// was just starting can miss the first signal and keep the engine waiting.
    fn stop(self: &Arc<Self>) {
        let mut state = self.state.lock().unwrap();
        let Some(child) = state.child.as_ref() else { return };
        terminate(child);
        if std::mem::replace(&mut state.stopped, true) {
            return;
        }
        let process = self.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_secs(1));
                match process.state.lock().unwrap().child.as_ref() {
                    Some(child) => terminate(child),
                    None => return,
                }
            }
        });
    }
}

/// Gives the engine its own process group, so that its children can be stopped with it.
#[cfg(unix)]
fn prepare(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(unix)]
fn terminate(child: &Child) {
    // SAFETY: plain system call. The child has not been waited for, so its id is still its own.
    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGTERM) };
}

/// Keeps a console window from flashing up.
#[cfg(windows)]
fn prepare(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Windows has no equivalent of SIGTERM for a process without a window, so this ends the whole
/// tree at once.
#[cfg(windows)]
fn terminate(child: &Child) {
    let mut command = Command::new("taskkill.exe");
    prepare(&mut command);
    let _ = command
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;

    /// Tests never run the real engine: this writes a stand-in script. The folder is the same on
    /// every run, so that they do not pile up.
    fn fake(name: &str, script: &str) -> Engine {
        let root = std::env::temp_dir().join(format!("sapu-core-test-{name}"));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("mole");
        std::fs::write(&path, format!("#!/bin/bash\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
        Engine::new(root, Os::CURRENT)
    }

    fn finish(run: &Run) -> (Vec<String>, Result<(), Error>) {
        let mut lines = Vec::new();
        loop {
            match run.events.recv_blocking().expect("a run always ends with Finished") {
                Event::Line(line) => lines.push(line),
                Event::Finished(result) => return (lines, result),
            }
        }
    }

    #[test]
    fn streams_both_outputs_in_order_without_escapes() {
        let engine = fake("stream", r#"printf '\e[1;32mone\e[0m\n'; echo two >&2; printf 'three'"#);
        let (lines, result) = finish(&engine.preview().unwrap());
        assert_eq!(lines, ["one", "two", "three"]);
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn reports_failures_with_the_output() {
        let (_, result) = finish(&fake("fail", "echo broken; exit 3").clean().unwrap());
        let Err(Error::Failed(message)) = result else { panic!("{result:?}") };
        assert!(message.contains("broken") && message.contains('3'), "{message}");
        let missing = Engine::new("/nonexistent".into(), Os::CURRENT);
        assert!(matches!(missing.preview(), Err(Error::Missing(_))));
        assert!(matches!(missing.status().answer.recv_blocking().unwrap(), Err(Error::Missing(_))));
    }

    #[test]
    fn large_error_output_does_not_block_an_answer() {
        let engine = fake("stderr", r#"head -c 300000 /dev/zero >&2; echo '{"host":"box"}'"#);
        let status = engine.status().answer.recv_blocking().unwrap().unwrap();
        assert_eq!(status.host.as_deref(), Some("box"));
        let garbage = fake("garbage", "echo nope").status().answer.recv_blocking().unwrap();
        assert!(matches!(garbage, Err(Error::Unreadable(_))));
    }

    #[test]
    fn a_stop_is_reported_only_after_the_engine_has_exited() {
        let mark = std::env::temp_dir().join("sapu-core-test-mark");
        let script = format!("trap 'sleep 0.3; touch {}; exit 0' TERM; echo ready; sleep 30", mark.display());
        let run = fake("stop", &script).clean().unwrap();
        assert_eq!(run.events.recv_blocking(), Ok(Event::Line("ready".into())));
        run.stopper().stop();
        assert_eq!(finish(&run).1, Err(Error::Stopped));
        assert!(mark.exists());
        std::fs::remove_file(mark).unwrap();
    }

    /// Stops at many different moments, including while a child is being launched.
    #[test]
    fn a_stop_always_reaches_the_engine_and_its_children() {
        let engine = fake(
            "stress",
            "echo ready; for i in {1..200}; do /usr/bin/true; done; sleep 30 & wait; sleep 30",
        );
        thread::scope(|scope| {
            for index in 0..24 {
                let engine = &engine;
                scope.spawn(move || {
                    let run = engine.clean().unwrap();
                    run.events.recv_blocking().unwrap();
                    thread::sleep(Duration::from_millis(index * 7));
                    let stopped = Instant::now();
                    run.stopper().stop();
                    assert_eq!(finish(&run).1, Err(Error::Stopped));
                    assert!(stopped.elapsed() < Duration::from_secs(8));
                });
            }
        });
    }

    #[test]
    fn stopping_everything_waits_for_all_of_it() {
        let engine = fake("all", "trap 'sleep 0.3; exit 0' TERM; echo ready; sleep 30");
        let clean = engine.clone().clean().unwrap();
        let (preview, analysis) = (engine.preview().unwrap(), engine.analyze("/".into()));
        for run in [&clean, &preview] {
            assert_eq!(run.events.recv_blocking(), Ok(Event::Line("ready".into())));
        }
        engine.stop_all(Duration::from_secs(8));
        // Everything has exited, so the results arrive without further waiting.
        assert_eq!(finish(&clean).1, Err(Error::Stopped));
        assert_eq!(finish(&preview).1, Err(Error::Stopped));
        assert!(matches!(analysis.answer.recv_blocking(), Ok(Err(Error::Stopped))));
        assert!(engine.started.lock().unwrap().iter().all(|p| p.upgrade().is_none_or(|p| !p.is_running())));
    }

    #[test]
    fn dropping_a_run_stops_the_engine() {
        let run = fake("drop", "echo ready; sleep 30").preview().unwrap();
        let events = run.events.clone();
        assert_eq!(events.recv_blocking(), Ok(Event::Line("ready".into())));
        drop(run);
        assert_eq!(events.recv_blocking(), Ok(Event::Finished(Err(Error::Stopped))));
    }
}
