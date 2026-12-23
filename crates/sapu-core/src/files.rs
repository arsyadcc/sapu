use std::path::Path;

/// Moves an item to the Trash (macOS, Linux) or the Recycle Bin (Windows). Never deletes for good.
pub fn move_to_trash(path: &Path) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut context = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        // The default asks Finder through AppleScript, which needs an automation permission.
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(path).map_err(|error| error.to_string())
}
