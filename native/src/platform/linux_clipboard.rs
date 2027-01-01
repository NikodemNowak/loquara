//! All that a program keeps in the clipboard of X11, to give it back later. arboard knows only one kind at a time.

use std::error::Error;
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::platform::PATIENCE;

/// Keeps the content out of clipboard managers.
const PRIVATE: &str = "x-kde-passwordManagerHint";
/// They tell of the content or change it.
const NO_CONTENT: [&str; 9] = [
    PRIVATE,
    "TARGETS",
    "MULTIPLE",
    "TIMESTAMP",
    "SAVE_TARGETS",
    "DELETE",
    "INSERT_PROPERTY",
    "INSERT_SELECTION",
    "x-special/gnome-icon-list",
];

struct Content {
    target: u32,
    kind: u32,
    format: u8,
    bytes: Vec<u8>,
}

pub struct Saved(Vec<Content>);

struct Client {
    x: RustConnection,
    window: u32,
    clipboard: u32,
    targets: u32,
}

impl Client {
    fn new() -> Result<Self, Box<dyn Error>> {
        let (x, screen) = RustConnection::connect(None)?;
        let window = x.generate_id()?;
        let root = x.setup().roots.get(screen).ok_or("no such screen")?.root;
        let events = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        x.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &events)?;
        let atom = |name: &[u8]| -> Result<u32, Box<dyn Error>> { Ok(x.intern_atom(false, name)?.reply()?.atom) };
        let (clipboard, targets) = (atom(b"CLIPBOARD")?, atom(b"TARGETS")?);
        Ok(Self { x, window, clipboard, targets })
    }

    /// Asks for one kind of the content. None when there is no such.
    fn read(&self, target: u32, until: Instant) -> Result<Option<Content>, Box<dyn Error>> {
        let (x, window) = (&self.x, self.window);
        let property = self.clipboard;
        let take = || x.get_property(true, window, property, AtomEnum::ANY, 0, u32::MAX / 4)?.reply_unchecked();
        let incremental = x.intern_atom(false, b"INCR")?.reply()?.atom;
        x.convert_selection(window, self.clipboard, target, property, x11rb::CURRENT_TIME)?;
        x.flush()?;
        // Large ones come in parts, the last of which is empty.
        let mut parts: Option<Content> = None;
        while Instant::now() < until {
            let has_part = match x.poll_for_event()? {
                Some(Event::SelectionNotify(event)) if event.target == target => {
                    if event.property == x11rb::NONE {
                        return Ok(None);
                    }
                    parts.is_none()
                }
                Some(Event::PropertyNotify(event)) => parts.is_some() && event.state == Property::NEW_VALUE,
                Some(_) => false,
                None => {
                    sleep(Duration::from_millis(1));
                    false
                }
            };
            if !has_part {
                continue;
            }
            let Some(reply) = take()? else { return Ok(None) };
            let part = Content { target, kind: reply.type_, format: reply.format, bytes: reply.value };
            match &mut parts {
                None if part.kind != incremental => return Ok(Some(part)),
                None => parts = Some(Content { bytes: Vec::new(), ..part }),
                Some(_) if part.bytes.is_empty() => return Ok(parts),
                Some(all) => {
                    (all.kind, all.format) = (part.kind, part.format);
                    all.bytes.extend(part.bytes);
                }
            }
        }
        Err("the other program takes too long".into())
    }

    fn save(&self) -> Result<Saved, Box<dyn Error>> {
        let until = Instant::now() + PATIENCE;
        let Some(targets) = self.read(self.targets, until)? else { return Ok(Saved(Vec::new())) };
        let targets = targets.bytes.as_chunks().0.iter().map(|&atom| u32::from_ne_bytes(atom));
        let mut named = Vec::new();
        for target in targets {
            let name = String::from_utf8_lossy(&self.x.get_atom_name(target)?.reply()?.name).into_owned();
            named.push((target, name));
        }
        // Many programs turn a picture into every other kind on request, which takes them long.
        let picture = named.iter().find(|(_, name)| name == "image/png");
        let picture = picture.or_else(|| named.iter().find(|(_, name)| name.starts_with("image/"))).map(|(at, _)| *at);
        let is_wanted = |target: u32, name: &str| {
            !NO_CONTENT.contains(&name) && (!name.starts_with("image/") || Some(target) == picture)
        };
        let mut saved = Vec::new();
        for (target, _) in named.iter().filter(|(target, name)| is_wanted(*target, name)) {
            match self.read(*target, until) {
                Ok(content) => saved.extend(content),
                // Better a part of it than nothing.
                Err(_) if !saved.is_empty() => break,
                Err(reason) => return Err(reason),
            }
        }
        Ok(Saved(saved))
    }

    /// Answers whoever wants to paste, until somebody copies something else.
    fn offer(&self, saved: &Saved) -> Result<(), Box<dyn Error>> {
        loop {
            match self.x.wait_for_event()? {
                Event::SelectionClear(_) => return Ok(()),
                Event::SelectionRequest(request) => {
                    // The other program may be gone, which is no reason to stop.
                    let property = self.answer(&request, saved).unwrap_or(x11rb::NONE);
                    let SelectionRequestEvent { time, requestor, selection, target, .. } = request;
                    let notify = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time,
                        requestor,
                        selection,
                        target,
                        property,
                    };
                    self.x.send_event(false, requestor, EventMask::NO_EVENT, notify)?;
                    self.x.flush()?;
                }
                _ => {}
            }
        }
    }

    /// Where the content is now.
    fn answer(&self, request: &SelectionRequestEvent, saved: &Saved) -> Result<u32, Box<dyn Error>> {
        let (x, window) = (&self.x, request.requestor);
        // Old programs name no property.
        let property = if request.property == x11rb::NONE { request.target } else { request.property };
        if request.target == self.targets {
            let targets: Vec<u32> = saved.0.iter().map(|content| content.target).chain([self.targets]).collect();
            x.change_property32(PropMode::REPLACE, window, property, AtomEnum::ATOM, &targets)?.check()?;
            return Ok(property);
        }
        let content = saved.0.iter().find(|content| content.target == request.target).ok_or("no such content")?;
        let count = content.bytes.len() / usize::from(content.format.max(8) / 8);
        let Content { kind, format, bytes, .. } = content;
        x.change_property(PropMode::REPLACE, window, property, *kind, *format, count as u32, bytes)?.check()?;
        Ok(property)
    }
}

/// None when it is not known what is there.
pub fn save() -> Option<Saved> {
    Client::new().and_then(|client| client.save()).inspect_err(|e| eprintln!("the clipboard was not saved: {e}")).ok()
}

pub fn restore(mut saved: Saved) -> Result<(), String> {
    let is_empty = saved.0.is_empty();
    let mut own = || -> Result<Client, Box<dyn Error>> {
        let client = Client::new()?;
        let owner = if is_empty { x11rb::NONE } else { client.window };
        // It may be a password that was kept out of the history. Otherwise it is there already.
        let private = client.x.intern_atom(false, PRIVATE.as_bytes())?.reply()?.atom;
        saved.0.push(Content { target: private, kind: private, format: 8, bytes: b"secret".to_vec() });
        client.x.set_selection_owner(owner, client.clipboard, x11rb::CURRENT_TIME)?.check()?;
        Ok(client)
    };
    let client = own().map_err(|e| e.to_string())?;
    if !is_empty {
        spawn(move || _ = client.offer(&saved).inspect_err(|e| eprintln!("the clipboard is lost: {e}")));
    }
    Ok(())
}
