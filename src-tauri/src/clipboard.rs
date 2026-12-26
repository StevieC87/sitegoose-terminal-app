//! Files copied in the file manager (Files, Explorer): pasted into a tab as their paths, the way
//! Claude Code reads a PDF or a picture from a path. Text and pictures go through the page.

/// The copied files' paths, if the clipboard holds files. Linux needs GTK's main thread.
#[cfg(target_os = "linux")]
pub fn files(app: &tauri::AppHandle) -> Vec<String> {
    use gtk::gio::prelude::FileExt;
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = app.run_on_main_thread(move || {
        let clip = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        let out: Vec<String> = if clip.wait_is_uris_available() {
            clip.wait_for_uris()
                .iter()
                .filter_map(|u| gtk::gio::File::for_uri(u).path().map(|p| p.to_string_lossy().to_string()))
                .collect()
        } else {
            vec![]
        };
        let _ = tx.send(out);
    });
    rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap_or_default()
}

#[cfg(windows)]
pub fn files(_app: &tauri::AppHandle) -> Vec<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
    use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};
    const CF_HDROP: u32 = 15;
    let mut out = vec![];
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
            return out;
        }
        let h = GetClipboardData(CF_HDROP) as HDROP;
        if !h.is_null() {
            let n = DragQueryFileW(h, u32::MAX, std::ptr::null_mut(), 0);
            for i in 0..n.min(200) {
                let len = DragQueryFileW(h, i, std::ptr::null_mut(), 0);
                let mut buf = vec![0u16; len as usize + 1];
                DragQueryFileW(h, i, buf.as_mut_ptr(), buf.len() as u32);
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
        }
        CloseClipboard();
    }
    out
}

#[cfg(target_os = "macos")]
pub fn files(_app: &tauri::AppHandle) -> Vec<String> {
    vec![] // Finder copies come through as text names only; drag the files onto the tab instead
}
