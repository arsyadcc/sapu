/// What `clean` found or did, read from the engine's text output.
///
/// The engines share their symbols, with two traps. `○` marks something that would be cleaned, but
/// also some things the engine leaves alone; only the text tells them apart. And sizes follow a `·`
/// on macOS and Linux but stand in parentheses on Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CleanReport {
    pub sections: Vec<Section>,
    /// Warnings printed before the first section, such as what needs administrator rights.
    pub notes: Vec<String>,
    pub summary: Vec<String>,
    in_summary: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Would be cleaned.
    Item,
    Done,
    /// Skipped, or needs a permission.
    Note,
    /// Reported for the user to decide; never cleaned automatically.
    Hint,
    Failure,
}

impl CleanReport {
    /// Reads one line of engine output, without escape sequences.
    pub fn consume(&mut self, raw: &str) {
        let line = raw.trim();
        if line.is_empty() {
            return;
        }
        if line.starts_with("====") {
            self.in_summary = !self.in_summary;
            return;
        }
        if self.in_summary {
            self.summary.push(line.into());
            return;
        }
        if let Some(title) = line.strip_prefix('➤') {
            self.sections.push(Section { title: title.trim().into(), lines: Vec::new() });
            return;
        }

        let mut rest = line.chars();
        let kind = match rest.next() {
            Some('○') if !is_left_alone(line) => Kind::Item,
            Some('○' | '◎' | '●') => Kind::Note,
            Some('✓') => Kind::Done,
            Some('⊙') => Kind::Hint,
            Some('☻') => Kind::Failure,
            _ => return,
        };
        // The engine speaks to someone at a terminal; here the app itself needs the permission.
        let body = &rest.as_str().trim().replace("to your terminal", "to Sapu");
        match self.sections.last_mut() {
            Some(section) => {
                let (title, detail) = split_detail(body);
                section.lines.push(Line { kind, title, detail });
            }
            None if body.contains("sudo") => {
                self.notes.push("System caches need administrator rights and are skipped.".into());
            }
            None if body.contains("--dry-run") => {}
            None => self.notes.push(body.into()),
        }
    }

    /// How many lines a clean would act on.
    pub fn item_count(&self) -> usize {
        self.sections.iter().flat_map(|s| &s.lines).filter(|l| l.kind == Kind::Item).count()
    }
}

/// Whether the engine says it will not touch this. Anything unfamiliar counts as "would be cleaned":
/// a preview may list too much, but must never call something skipped that is then deleted.
fn is_left_alone(line: &str) -> bool {
    line.split(" · ")
        .skip(1)
        .any(|part| ["would skip", "skipped", "left alone"].iter().any(|word| part.starts_with(word)))
}

fn split_detail(body: &str) -> (String, String) {
    if let Some((title, detail)) = body.split_once(" · ") {
        let detail = detail.strip_suffix(" dry").unwrap_or(detail);
        return (title.trim().into(), detail.trim().into());
    }
    // Windows: "Name (12 items, 3.4MB dry)". Names may contain parentheses, so only a last group
    // that holds a number counts.
    if let Some((title, group)) = body.strip_suffix(')').and_then(|b| b.rsplit_once(" ("))
        && group.starts_with(|c: char| c.is_ascii_digit())
    {
        let detail = group.strip_suffix(" dry").unwrap_or(group);
        return (title.trim().into(), detail.into());
    }
    (body.strip_suffix(" dry").unwrap_or(body).into(), String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> CleanReport {
        let mut report = CleanReport::default();
        text.lines().for_each(|line| report.consume(line));
        report
    }

    fn line(kind: Kind, title: &str, detail: &str) -> Line {
        Line { kind, title: title.into(), detail: detail.into() }
    }

    #[test]
    fn reads_the_macos_engine() {
        let report = read(
            "Clean Your Mac\n◎ System caches need sudo, run sudo -v && mo clean --dry-run\n⚙ Info\n\n➤ User essentials\n\
             \x20 ○ User app cache · 12 items, 102.5MB dry\n  ◎ Trash · skipped, grant Full Disk Access to your terminal\n\
             \x20 ⊙ Large folder · 4GB\n  ✓ Nothing to clean\n\n======\nDry run complete\n\
             Potential space: 102.5MB\n======\nafter",
        );
        assert_eq!(report.notes, ["System caches need administrator rights and are skipped."]);
        assert_eq!(report.summary, ["Dry run complete", "Potential space: 102.5MB"]);
        assert_eq!(
            report.sections[0].lines,
            [
                line(Kind::Item, "User app cache", "12 items, 102.5MB"),
                line(Kind::Note, "Trash", "skipped, grant Full Disk Access to Sapu"),
                line(Kind::Hint, "Large folder", "4GB"),
                line(Kind::Done, "Nothing to clean", ""),
            ]
        );
        assert_eq!(report.item_count(), 1);
    }

    /// Every wording the engines use after `○`.
    #[test]
    fn a_preview_never_calls_something_skipped_that_would_be_deleted() {
        for deleted in [
            "npm cache · would clean",
            "Homebrew cleanup · would free 1.2GB",
            "Trash · would empty, 3 items",
            "Would clean 4 mail attachments older than 30d, about 12MB",
            "Chrome Service Worker, would clean 5MB, 2 protected",
            "Docker · would prune dangling images",
            "Unused Flatpak runtimes · would run flatpak uninstall --user --unused",
            "uv cache",
            "Something new · in words nobody has seen",
        ] {
            assert_eq!(read(&format!("➤ A\n  ○ {deleted}")).item_count(), 1, "{deleted}");
        }
        for kept in [
            "pnpm cache · would skip (pnpm busy)",
            "Trash · would skip (whitelist)",
            "Journal and package cache · skipped without sudo",
            "Package cache · skipped, rpm-ostree could not be asked",
            "Cache folder ~/x is redirected elsewhere · left alone",
        ] {
            assert_eq!(read(&format!("➤ A\n  ○ {kept}")).item_count(), 0, "{kept}");
        }
    }

    #[test]
    fn linux_lines_left_alone_are_not_items() {
        let report = read(
            "➤ System\n  ○ Package cache · 1.2GB dry\n  ○ Journal logs · skipped without sudo\n\
             \x20 ○ Package cache · skipped while pacman is running",
        );
        let kinds: Vec<_> = report.sections[0].lines.iter().map(|l| l.kind).collect();
        assert_eq!(kinds, [Kind::Item, Kind::Note, Kind::Note]);
        assert_eq!(report.item_count(), 1);
    }

    #[test]
    fn reads_the_windows_engine() {
        let report = read(
            "➤ User files\r\n  ○ Temp files (12 items, 3.4MB dry)\r\n  ○ Cache (x86) (1.0MB dry)\r\n\
             \x20 ● Running without admin (some skipped)\r\n  ✓ Thumbnails (2.0MB)\r\n  ☻ Cleanup error: denied",
        );
        assert_eq!(
            report.sections[0].lines,
            [
                line(Kind::Item, "Temp files", "12 items, 3.4MB"),
                line(Kind::Item, "Cache (x86)", "1.0MB"),
                line(Kind::Note, "Running without admin (some skipped)", ""),
                line(Kind::Done, "Thumbnails", "2.0MB"),
                line(Kind::Failure, "Cleanup error: denied", ""),
            ]
        );
    }
}
