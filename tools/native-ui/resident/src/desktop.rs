//! Only the Win32 thread reads CPUI input or acknowledges a frame. The
//! inherited pipe can wake it, including when the resident is hidden.
use crate::{
    keyboard::Selection,
    layout::Layout,
    native::{Dib, Key, Message, Native, Pointer},
    paint::Resident,
};
use cpui::{App, Context, CursorIcon, Offscreen, Theme, Ui};
use std::{io, sync::mpsc::sync_channel};
use waku_ui_client::{Action, Client, Command, Event, Role, State};

struct Scene {
    resident: Resident,
    state: State,
    action: Option<Action>,
}

impl App for Scene {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(action) = self.resident.draw(ui, &self.state, Layout::of(&self.state)) {
            self.action = Some(action);
        }
    }
}

struct Surface {
    ctx: Context,
    image: Offscreen,
    dib: Dib,
    layout: Layout,
    dark: bool,
}

fn theme(dark: bool) -> Theme {
    if dark { Theme::dark() } else { Theme::light() }
}

impl Surface {
    fn new(layout: Layout, dark: bool) -> io::Result<Self> {
        // Offscreen truncates the product to whole pixels. A quarter of a
        // physical pixel is enough guard for fractional DPI roundoff.
        let (w, h) = layout.size();
        let pad = 0.25 / layout.scale;
        let image = Offscreen::new_transparent(w + pad, h + pad, layout.scale)
            .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Self {
            ctx: Context::new(theme(dark)),
            image,
            dib: Dib::new(layout)?,
            layout,
            dark,
        })
    }

    fn pointer(&mut self, event: Pointer) -> bool {
        let input = &mut self.ctx.input;
        match event {
            Pointer::Move(x, y) => {
                input.pointer = Some((x, y));
                return self.ctx.pointer_moved();
            }
            Pointer::Press(x, y, _) => {
                input.pointer = Some((x, y));
                input.pressed = true;
                input.down = true;
            }
            Pointer::Release(x, y) => {
                if !input.down {
                    return false;
                }
                input.pointer = Some((x, y));
                input.released = true;
                input.down = false;
            }
            Pointer::Secondary(x, y) => {
                input.pointer = Some((x, y));
                input.secondary = true;
            }
            Pointer::Cancel if !input.down => return false,
            Pointer::Cancel | Pointer::Leave => {
                input.pointer = None;
                input.cancel = input.down;
                input.released = input.down;
                input.down = false;
            }
        }
        true
    }

    fn draw(&mut self, scene: &mut Scene, window: &mut Native, place: bool) -> io::Result<()> {
        if self.dark != scene.state.dark {
            self.dark = scene.state.dark;
            self.ctx.set_theme(theme(self.dark));
        }
        let mut frame = self.ctx.frame(&mut self.image, scene);
        let mut dirty = place || frame.damaged > 0.;
        // A new layout needs its hit boxes. A page click also asks to draw
        // once more. Only the settled image is copied to the layered window.
        if place || frame.repaint || self.ctx.hover_changed() {
            frame = self.ctx.frame(&mut self.image, scene);
            dirty |= frame.damaged > 0.;
        }
        window.cursor(
            frame.cursor == CursorIcon::Pointer,
            self.ctx.input.pointer.is_some(),
        );
        if dirty {
            window.present(self.layout, &mut self.dib, self.image.snapshot(), place)?;
        }
        Ok(())
    }
}

struct Desktop {
    client: Client,
    scene: Scene,
    window: Native,
    surface: Option<Surface>,
}

impl Desktop {
    fn send(&self, event: Event) -> io::Result<()> {
        if self.client.send(event) {
            Ok(())
        } else {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    fn draw(&mut self, place: bool) -> io::Result<()> {
        let s = &self.scene.state;
        if s.visible {
            let layout = Layout::of(s);
            let new_surface = self.surface.as_ref().is_none_or(|surface| {
                let old = surface.layout;
                old.scale != layout.scale
                    || old.bounds.w != layout.bounds.w
                    || old.bounds.h != layout.bounds.h
            });
            if new_surface {
                self.surface = Some(Surface::new(layout, s.dark)?);
            }
            let surface = self.surface.as_mut().expect("visible surface");
            surface.layout = layout;
            surface.draw(&mut self.scene, &mut self.window, place || new_surface)?;
            if let Some(action) = self.scene.action.take() {
                self.send(Event::Input(action))?;
            }
        } else if place {
            self.window.hide()?;
            self.scene.resident.cancel_tray_click();
            self.surface = None;
        }
        if place {
            self.send(Event::Painted {
                revision: self.scene.state.revision,
                hwnd: self.window.id(),
                adapter: None,
                presents: 0,
            })?;
        }
        Ok(())
    }

    fn verify(&mut self) -> io::Result<()> {
        // Both an external move and a missed window message can strand the
        // strip. A deliberate hide during a game must stay hidden.
        let s = &self.scene.state;
        if !self.window.settled(Layout::of(s), s.visible) {
            self.draw(true)?;
        }
        Ok(())
    }

    fn apply(&mut self, state: State) -> io::Result<()> {
        validate(&state)?;
        let old = &self.scene.state;
        let place = state.visible != old.visible || Layout::of(old) != Layout::of(&state);
        if self
            .scene
            .resident
            .selection
            .is_some_and(|target| target.locate(&state).is_none())
        {
            // Hidden, switched to island, removed or no longer actionable.
            self.clear_selection();
        }
        self.scene.state = state;
        self.draw(place)
    }

    fn clear_selection(&mut self) {
        self.scene.resident.selection = None;
        self.window.release_keyboard();
    }

    fn focus(&mut self, tray: bool, back: bool) -> io::Result<()> {
        let current = self.scene.resident.selection;
        let next = Selection::step(&self.scene.state, current, tray, back);
        if next.is_none() && current.is_none() {
            return Ok(());
        }
        if let Some(surface) = self.surface.as_mut() {
            surface.pointer(Pointer::Cancel);
        }
        self.scene.resident.cancel_tray_click();
        if next.is_none() {
            self.clear_selection();
        } else {
            self.scene.resident.selection = next;
        }
        self.draw(false)
    }

    fn keyboard(&mut self, enable: bool) -> io::Result<()> {
        if self.scene.resident.selection.is_some() && !(enable && self.window.take_keyboard()) {
            self.clear_selection();
            self.draw(false)?;
        }
        Ok(())
    }

    fn key(&mut self, key: Key) -> io::Result<()> {
        let Some(selected) = self.scene.resident.selection else {
            return Ok(());
        };
        let s = &self.scene.state;
        let next = match key {
            Key::Arrow { back } => selected.arrow(s, back),
            Key::Tab { back } => selected.tab(s, back),
            Key::Boundary { end } => selected.boundary(s, end),
            Key::Escape => None,
            Key::Activate { menu } => {
                if let Some(action) = selected.action(s, menu) {
                    self.clear_selection();
                    self.send(Event::Input(action))?;
                    self.draw(false)?;
                }
                return Ok(());
            }
        };
        if next.is_none() {
            self.clear_selection();
        } else {
            self.scene.resident.selection = next;
        }
        self.draw(false)
    }

    fn listen(&mut self) -> io::Result<()> {
        let (tx, rx) = sync_channel(4);
        let hwnd = self.window.id();
        self.client
            .listen(move |cmd| tx.send(cmd).is_ok() && Native::wake(hwnd))?;
        self.draw(true)?;
        loop {
            match self.window.next(self.scene.state.scale)? {
                Message::Commands => {
                    for cmd in rx.try_iter().take(4) {
                        match cmd {
                            Command::Update(next) => self.apply(*next)?,
                            Command::Focus { tray, back } => self.focus(tray, back)?,
                            Command::Keyboard(enable) => self.keyboard(enable)?,
                            Command::Ping(id) => {
                                self.verify()?;
                                self.send(Event::Pong(id))?;
                            }
                            Command::Quit => return Ok(()),
                        }
                    }
                }
                Message::Key(key) => self.key(key)?,
                Message::Verify => self.verify()?,
                Message::Blur => self.keyboard(false)?,
                Message::Pointer(event) => {
                    if matches!(event, Pointer::Press(..) | Pointer::Secondary(..)) {
                        self.clear_selection();
                    }
                    if self.surface.is_some()
                        && let Pointer::Press(x, y, true) = event
                        && let Some(action) = self.scene.resident.tray_double(x, y)
                    {
                        // Skip CPUI's second press. The matching release has
                        // no held button, so it cannot emit another left click.
                        self.send(Event::Input(action))?;
                        continue;
                    }
                    if self
                        .surface
                        .as_mut()
                        .is_some_and(|surface| surface.pointer(event))
                    {
                        self.draw(false)?;
                    }
                }
                Message::Refresh if self.scene.state.visible => self.draw(true)?,
                Message::Refresh => {}
                Message::Quit => return Ok(()),
            }
        }
    }
}

fn validate(state: &State) -> io::Result<()> {
    let area = state.rect;
    if !(0.5..=8.).contains(&state.scale)
        || !(1..=65536).contains(&area.w)
        || !(1..=4096).contains(&area.h)
        || i64::from(area.w) * i64::from(area.h) > 16 * 1024 * 1024
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid resident bounds",
        ));
    }
    Ok(())
}

pub(crate) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (client, state) = Client::open(Role::Resident)?;
    validate(&state)?;
    let mut app = Desktop {
        window: Native::new(Layout::of(&state))?,
        scene: Scene {
            resident: Resident::new()?,
            state,
            action: None,
        },
        surface: None,
        client,
    };
    if let Err(error) = app.listen() {
        app.client.send(Event::Failed);
        return Err(error.into());
    }
    Ok(())
}
