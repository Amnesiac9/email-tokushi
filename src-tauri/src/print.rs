//! Printing an email's print document (`printDocument` in
//! `src/lib/emailHtml.ts`: a whole page that prints itself once loaded).

/// Print the document from a webview of its own, never shown.  Returns
/// false where the page can print it itself: from a frame, which WebKitGTK
/// can't print (only a view's main page).
#[cfg(target_os = "linux")]
pub fn print(window: &tauri::WebviewWindow, html: String) -> tauri::Result<bool> {
    use std::cell::Cell;
    use std::rc::Rc;
    use webkit2gtk::{PrintOperationExt, WebView, WebViewExt};

    let parent = window.clone();
    window.with_webview(move |webview| {
        // The app's web context: images it already loaded come from its cache.
        let Some(context) = webview.inner().context() else { return };
        let view = WebView::builder().web_context(&context).build();
        // Nothing else keeps the view: this does until it prints, then the
        // print operation does until it's done (or cancelled).
        let held = Rc::new(Cell::new(None));
        let holder = held.clone();
        view.connect_print(move |_, operation| {
            let view: Option<WebView> = holder.take();
            operation.connect_finished(move |_| {
                let _ = &view;
            });
            operation.run_dialog(parent.gtk_window().ok().as_ref());
            true
        });
        view.load_html(&html, None);
        held.set(Some(view));
    })?;
    Ok(true)
}

#[cfg(not(target_os = "linux"))]
pub fn print(_window: &tauri::WebviewWindow, _html: String) -> tauri::Result<bool> {
    Ok(false)
}
