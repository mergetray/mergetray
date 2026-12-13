//! Reads the macOS clipboard for what the web view can't see: the paths of
//! files copied in Finder. The web view only gets their names and icons.

/// Paths of the files on the clipboard, in order. Empty when it holds no files.
pub(crate) fn file_paths() -> Vec<String> {
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::{NSArray, NSString};

    // Finder writes this list alongside its file URLs, as plain paths.
    // macOS shares it only while the person is pasting (Cmd-V), and gives
    // nothing to a read at any other time.
    let pasteboard = NSPasteboard::generalPasteboard();
    let filenames = NSString::from_str("NSFilenamesPboardType");
    let paths: Vec<String> = pasteboard
        .propertyListForType(&filenames)
        .and_then(|list| list.downcast::<NSArray>().ok())
        .map_or_default(|list| {
            list.iter()
                .filter_map(|item| item.downcast::<NSString>().ok())
                .map(|path| path.to_string())
                .collect()
        });
    if paths.is_empty() {
        let has_files = pasteboard
            .types()
            .is_some_and(|types| types.containsObject(&filenames));
        if has_files {
            tracing::warn!("the clipboard holds files, but macOS didn't share their paths");
        }
    }
    paths
}
