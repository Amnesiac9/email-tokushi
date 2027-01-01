//! The webview's own right-click menu.  WebView2's has a Print item that
//! prints the whole window, message list and all; emails are printed from
//! the app (`src/lib/print.ts`), so it goes.  WebKitGTK's menu has none.

pub fn setup(app: &tauri::App) {
    #[cfg(windows)]
    {
        use tauri::Manager;
        let Some(window) = app.get_webview_window("main") else { return };
        let asked = window.with_webview(|webview| {
            if let Err(e) = webview2::without_print(&webview.controller()) {
                tracing::warn!(error = %e, "couldn't take Print out of the right-click menu");
            }
        });
        if let Err(e) = asked {
            tracing::warn!(error = %e, "couldn't reach the webview's right-click menu");
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(windows)]
mod webview2 {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Controller, ICoreWebView2_11};
    use webview2_com::{take_pwstr, ContextMenuRequestedEventHandler};
    use windows::core::{Interface, Result, PWSTR};

    /// Drop Print from each menu before it shows.
    pub fn without_print(controller: &ICoreWebView2Controller) -> Result<()> {
        let handler = ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: called on the webview's thread with a live menu; each
            // name is ours to free, which `take_pwstr` does.
            unsafe {
                let items = args.MenuItems()?;
                let mut count = 0;
                items.Count(&mut count)?;
                // From the end, so removing one doesn't shift the rest.
                for i in (0..count).rev() {
                    let mut name = PWSTR::null();
                    items.GetValueAtIndex(i)?.Name(&mut name)?;
                    // The item's fixed name, not its translated label.
                    if take_pwstr(name) == "print" {
                        items.RemoveValueAtIndex(i)?;
                    }
                }
            }
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: on the webview's thread (`with_webview`); the handler stays for the app's life.
        unsafe { controller.CoreWebView2()?.cast::<ICoreWebView2_11>()?.add_ContextMenuRequested(&handler, &mut token) }
    }
}
