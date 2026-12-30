#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
//! She only opens this window while the user needs her full panel.

#[cfg(windows)]
mod behavior;
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod panel;

#[cfg(not(windows))]
fn main() {
    eprintln!("Wakuwaku's native panel currently needs Windows.");
}

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    use gpui::{Application, GraphicalEnvironment, WindowingRequest, prelude::*};
    use gpui_platform_windows::WindowsPlatform;
    use std::{io, rc::Rc};
    use waku_ui_client::{Client, Event, Role};

    let (client, state) = Client::open(Role::Panel)?;
    let (tx, rx) = async_channel::bounded(12);
    client.listen(move |cmd| tx.send_blocking(cmd).is_ok())?;

    let platform = WindowsPlatform::new(false).map_err(|e| {
        client.send(Event::Failed);
        io::Error::other(e)
    })?;
    // WindowsPlatform's default launch path panics on a missing device.
    // Its explicit windowing request uses the same graphics session but
    // returns a Result. A display can disappear after the host chose it.
    Application::with_platform(Rc::new(platform))
        .with_windowing(WindowingRequest::Headless)
        .run(move |cx| {
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let graphics =
                cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect()));
            cx.spawn(async move |cx| {
                if graphics.await.is_err() {
                    client.send(Event::Failed);
                    cx.update(|cx| cx.quit());
                    return;
                }
                let sender = client.clone();
                let opening = cx.open_window(native::options(&state), move |window, cx| {
                    window.set_window_title("Wakuwaku");
                    cx.new(|cx| panel::Panel::new(sender, state, window, cx))
                });
                let Ok(handle) = opening.await else {
                    client.send(Event::Failed);
                    cx.update(|cx| cx.quit());
                    return;
                };
                while let Ok(cmd) = rx.recv().await {
                    if handle
                        .update(cx, |panel, window, cx| panel.receive(cmd, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        });
    Ok(())
}
