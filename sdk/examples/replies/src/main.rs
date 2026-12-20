#![cfg_attr(any(target_os = "none", wp2_sim), no_main, cfg_attr(target_os = "none", no_std))]

#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod avatar;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod font;
#[allow(dead_code)]
mod font_data;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod kbd;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod proto;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod ui;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod words;

#[cfg(not(any(target_os = "none", wp2_sim)))]
fn main() {}

#[cfg(any(target_os = "none", wp2_sim))]
mod device {
    use crate::kbd::{self, Chip, Draft, Key, Kind, Layer, MAX_KEYS};
    use crate::proto::{self, Host, Store};
    use crate::ui::{self, MsgHit, QUICK};
    use cmf_wp2_app::{Api, BUTTON, CROWN, Event, MESSAGE, PAUSE, RESUME, TOUCH_DOWN, TOUCH_MOVE, TOUCH_UP};
    use cmf_wp2_ui::haptic::{self, Motor};

    cmf_wp2_app::entry!(main);
    cmf_wp2_app::app_icon!();
    cmf_wp2_app::app_features!(cmf_wp2_app::PAGE);

    static mut STORE: Store = Store::new();
    static mut DRAFT: Draft = Draft::new();

    const HELLO_MS: u32 = 5000;
    const ACK_MS: u32 = 8000;
    const SENT_MS: u32 = 1800;
    const PRESS_MS: u32 = 90;
    const BACK_FIRST_MS: u32 = 450;
    const BACK_REPEAT_MS: u32 = 90;

    #[derive(Clone, Copy, PartialEq)]
    enum Scr {
        Inbox,
        Message,
        Read,
        Keys,
        Sending,
        Sent,
        Failed,
    }

    fn after(now: u32, t: u32) -> bool {
        (now.wrapping_sub(t) as i32) >= 0
    }

    struct Drag {
        x: i32,
        y: i32,
        step_y: i32,
        moved: bool,
    }

    struct App {
        st: &'static mut Store,
        d: &'static mut Draft,
        scr: Scr,
        sel: usize,
        cur: u8,
        layer: Layer,
        pressed: Option<usize>,
        press_end: u32,
        bk_next: Option<u32>,
        hello_at: Option<u32>,
        synced: bool,
        tries: u8,
        deadline: u32,
        quick: Option<usize>,
        why: &'static str,
        awake: bool,
        /// An event that came in while the list was scrolling: handled right after it.
        carry: Option<Event>,
        /// A finger down on the inbox: where it started, where the last card step was taken, and whether it moved.
        drag: Option<Drag>,
        /// The phone handed the reply to the app but saw no sign that the app sent it.
        unconfirmed: bool,
        /// First visible line when reading a long message.
        read_off: usize,
    }

    impl App {
        fn status_text(&self) -> &'static str {
            if self.synced {
                "New notifications from your phone appear here."
            } else if self.tries >= 3 {
                "Can't find the Watch Companion app on your phone. Open it and check Bluetooth."
            } else {
                "Waiting for your phone..."
            }
        }

        fn item_index(&self) -> Option<usize> {
            self.st.find(self.cur)
        }

        fn keys(&self, out: &mut [Key; MAX_KEYS]) -> usize {
            kbd::layout(self.layer, out)
        }

        fn paint(&mut self, api: &Api, now: u32) {
            match self.scr {
                Scr::Inbox => {
                    ui::inbox(api, self.st, self.sel, now, self.status_text(), "Crown to scroll - tap to open");
                }
                Scr::Message => match self.item_index() {
                    Some(i) => ui::message(api, &self.st.items[i], now),
                    None => {
                        self.scr = Scr::Inbox;
                        return self.paint(api, now);
                    }
                },
                Scr::Read => match self.item_index() {
                    Some(i) => {
                        self.read_off = self.read_off.min(self.read_max());
                        ui::read(api, &self.st.items[i], self.read_off);
                    }
                    None => {
                        self.scr = Scr::Inbox;
                        return self.paint(api, now);
                    }
                },
                Scr::Keys => {
                    let mut k = [Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space }; MAX_KEYS];
                    let n = self.keys(&mut k);
                    let mut sug = [Chip::EMPTY; 3];
                    let m = kbd::suggestions(self.d, &mut sug);
                    ui::keyboard(api, &k[..n], self.layer, self.d, &sug[..m]);
                }
                Scr::Sending => ui::sending(api),
                Scr::Sent => {
                    let (to, app) = match self.item_index() {
                        Some(i) => (self.st.items[i].title(), self.st.items[i].app()),
                        None => ("them", ""),
                    };
                    let text = match self.quick {
                        Some(q) => self.quick_text(q),
                        None => self.d.text(),
                    };
                    ui::sent(api, to, app, text, self.unconfirmed);
                }
                Scr::Failed => ui::failed(api, self.why),
            }
            if matches!(self.scr, Scr::Message | Scr::Read | Scr::Keys | Scr::Failed) {
                ui::back_btn(api);
            }
            api.show();
        }

        fn go(&mut self, api: &Api, scr: Scr, now: u32) {
            self.scr = scr;
            self.pressed = None;
            self.bk_next = None;
            let want = matches!(scr, Scr::Keys | Scr::Sending);
            if want != self.awake {
                api.keep_screen_on(want);
                self.awake = want;
            }
            self.paint(api, now);
        }

        /// The key and text parts of the keyboard that change on a tap, without redrawing the rest.
        fn repaint_typing(&self, api: &Api) {
            let mut sug = [Chip::EMPTY; 3];
            let m = kbd::suggestions(self.d, &mut sug);
            ui::field(api, self.d);
            ui::chips(api, &sug[..m]);
            ui::back_btn(api); // the chip row's background fill reaches under the button
        }

        /// Glides the inbox one card up or down. Time-based: if the watch is slow the glide is just shorter, never
        /// later. Another event arriving ends it at once and is handled next.
        fn scroll(&mut self, api: &Api, to: usize, now: u32) {
            let from = self.sel;
            self.sel = to;
            let start = api.now();
            loop {
                let el = api.now().wrapping_sub(start);
                if el >= ui::SCROLL_MS {
                    break;
                }
                ui::inbox_frame(api, self.st, from, to, (el * 256 / ui::SCROLL_MS) as i32, now);
                api.show();
                if let Some(e) = api.event(0) {
                    self.carry = Some(e);
                    break;
                }
            }
            self.paint(api, api.now());
        }

        fn alpha_layer(&self) -> Layer {
            if self.d.needs_cap() { Layer::Upper } else { Layer::Lower }
        }

        fn hello(&mut self, api: &Api, now: u32) {
            if self.synced {
                self.hello_at = None;
                return;
            }
            let mut b = [0u8; 2];
            let ok = api.send(proto::hello(&mut b)) == 0;
            self.tries = self.tries.saturating_add(1);
            // a phone that stays quiet (the app runs behind the watch face as a page) is asked less and less often
            let gap = if self.tries >= 8 { 15000 } else if ok { HELLO_MS } else { 3000 };
            self.hello_at = Some(now.wrapping_add(gap));
        }

        /// Takes in everything the phone has sent. Returns true when the screen needs a repaint.
        fn drain(&mut self, api: &Api, now: u32, motor: &mut Motor) -> bool {
            let mut buf = [0u8; 128];
            let mut dirty = false;
            while let Some(m) = api.recv(&mut buf) {
                let Some(h) = proto::parse(m) else { continue };
                match h {
                    Host::New { .. } => {
                        self.synced = true;
                        dirty |= self.st.apply(&h, now);
                    }
                    Host::Sync { .. } => {
                        self.synced = true;
                        dirty = true;
                    }
                    Host::Ack { id, status } => {
                        if self.scr == Scr::Sending && id == self.cur {
                            if status == 0 || status == 3 {
                                self.unconfirmed = status == 3;
                                self.remember_reply();
                                motor.play(haptic::DONE);
                                self.deadline = now.wrapping_add(if status == 3 { SENT_MS * 2 } else { SENT_MS });
                                self.go(api, Scr::Sent, now);
                            } else {
                                motor.play(haptic::ALERT);
                                self.why = if status == 2 { "That message is gone from your phone." } else { "Your phone couldn't send it. Try again." };
                                self.go(api, Scr::Failed, now);
                            }
                        }
                    }
                    Host::PicBegin { who, side } => {
                        crate::avatar::store().begin(who, side);
                    }
                    Host::PicData { who, off, data } => crate::avatar::store().data(who, off as usize, data),
                    Host::PicEnd { who } => dirty |= crate::avatar::store().end(who),
                    _ => dirty |= self.st.apply(&h, now),
                }
            }
            self.sel = self.sel.min(self.st.len.saturating_sub(1));
            dirty && matches!(self.scr, Scr::Inbox | Scr::Message | Scr::Read)
        }

        /// The text of quick-reply chip `q` on the message being answered.
        fn quick_text(&self, q: usize) -> &str {
            match self.st.find(self.cur) {
                Some(i) => self.st.items[i].quick(q),
                None => QUICK[q.min(2)],
            }
        }

        /// Sends the reply text to the phone and waits for its answer.
        fn start_send(&mut self, api: &Api, now: u32) {
            let text: &[u8] = match self.quick {
                Some(q) => self.quick_text(q).as_bytes(),
                None => self.d.bytes(),
            };
            let mut out = [0u8; 128];
            let mut rc = 0;
            for (k, c) in text.chunks(proto::R_CHUNK).enumerate() {
                let more = (k + 1) * proto::R_CHUNK < text.len();
                rc = api.send(proto::reply(&mut out, self.cur, more, c));
                if rc != 0 {
                    break;
                }
            }
            if rc == 0 {
                self.deadline = now.wrapping_add(ACK_MS);
                self.go(api, Scr::Sending, now);
            } else {
                self.why = if rc == -107 { "Your phone isn't connected to the Watch Companion app." } else { "The watch couldn't hand it to your phone." };
                self.go(api, Scr::Failed, now);
            }
        }

        fn read_max(&self) -> usize {
            self.item_index().map_or(0, |i| ui::read_total(&self.st.items[i]).saturating_sub(ui::READ_ROWS))
        }

        /// Moves the reading view to line `to` (kept within the text); repaints only when it changed.
        fn read_to(&mut self, api: &Api, to: i32, now: u32) {
            let to = to.clamp(0, self.read_max() as i32) as usize;
            if to != self.read_off {
                self.read_off = to;
                self.paint(api, now);
            }
        }

        fn open_keys(&mut self, api: &Api, now: u32) {
            self.quick = None;
            self.layer = self.alpha_layer();
            self.go(api, Scr::Keys, now);
        }

        fn tap_key(&mut self, api: &Api, idx: usize, now: u32, motor: &mut Motor) {
            let mut k = [Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space }; MAX_KEYS];
            let n = self.keys(&mut k);
            if idx >= n {
                return;
            }
            let before = self.layer;
            motor.play(haptic::TICK);
            match k[idx].kind {
                Kind::Char(c) => {
                    self.d.push(c);
                }
                Kind::Space => {
                    self.d.push(b' ');
                }
                Kind::Back => {
                    self.d.pop();
                    self.bk_next = Some(now.wrapping_add(BACK_FIRST_MS));
                }
                Kind::Shift => {
                    self.layer = if self.layer == Layer::Upper { Layer::Lower } else { Layer::Upper };
                }
                Kind::Layer(to) => {
                    self.layer = to;
                    if matches!(to, Layer::Lower) {
                        self.layer = self.alpha_layer();
                    }
                }
                Kind::Send => {
                    if !self.d.is_empty() {
                        self.quick = None;
                        return self.start_send(api, now);
                    }
                    return;
                }
            }
            if matches!(k[idx].kind, Kind::Char(_) | Kind::Space | Kind::Back) && matches!(self.layer, Layer::Lower | Layer::Upper) {
                self.layer = self.alpha_layer();
            }
            if self.layer != before || matches!(k[idx].kind, Kind::Layer(_)) {
                self.paint(api, now);
                return;
            }
            self.pressed = Some(idx);
            self.press_end = now.wrapping_add(PRESS_MS);
            ui::key(api, &k[idx], self.layer, true);
            self.repaint_typing(api);
            api.show();
        }

        fn release(&mut self, api: &Api) {
            self.bk_next = None;
            if let Some(i) = self.pressed.take() {
                let mut k = [Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space }; MAX_KEYS];
                let n = self.keys(&mut k);
                if i < n {
                    ui::key(api, &k[i], self.layer, false);
                    api.show();
                }
            }
        }

        fn touch(&mut self, api: &Api, x: i32, y: i32, now: u32, motor: &mut Motor) {
            if matches!(self.scr, Scr::Message | Scr::Read | Scr::Keys | Scr::Failed) && ui::in_rect(x, y, ui::BACK) {
                motor.play(haptic::TICK);
                self.back(api, now);
                return;
            }
            match self.scr {
                Scr::Inbox => {
                    if let Some((i, focus)) = ui::inbox_hit(self.st.len, self.sel, x, y) {
                        if focus {
                            self.cur = self.st.items[i].id;
                            self.st.items[i].unread = false;
                            self.go(api, Scr::Message, now);
                        } else {
                            motor.play(haptic::TICK);
                            if i.abs_diff(self.sel) == 1 {
                                self.scroll(api, i, now);
                            } else {
                                self.sel = i;
                                self.paint(api, now);
                            }
                        }
                    }
                }
                Scr::Message => {
                    let Some(i) = self.item_index() else { return };
                    let l = ui::msg_layout(&self.st.items[i]);
                    match ui::msg_hit(&l, x, y) {
                        Some(MsgHit::Read) => {
                            motor.play(haptic::TICK);
                            self.read_off = 0;
                            self.go(api, Scr::Read, now);
                        }
                        Some(MsgHit::Quick(q)) => {
                            motor.play(haptic::TICK);
                            self.quick = Some(q);
                            self.start_send(api, now);
                        }
                        Some(MsgHit::Reply) => {
                            motor.play(haptic::TICK);
                            self.open_keys(api, now);
                        }
                        Some(MsgHit::Dismiss) => {
                            let mut b = [0u8; 2];
                            api.send(proto::dismiss(&mut b, self.cur));
                            self.st.remove(self.cur);
                            self.sel = self.sel.min(self.st.len.saturating_sub(1));
                            self.go(api, Scr::Inbox, now);
                        }
                        None => {}
                    }
                }
                Scr::Read => {
                    if ui::read_hit(x, y) && self.item_index().is_some_and(|i| self.st.items[i].repliable()) {
                        motor.play(haptic::TICK);
                        self.open_keys(api, now);
                    }
                }
                Scr::Keys => {
                    let mut sug = [Chip::EMPTY; 3];
                    let m = kbd::suggestions(self.d, &mut sug);
                    if let Some(c) = ui::chip_hit(&sug[..m], x, y) {
                        motor.play(haptic::TICK);
                        let w = sug[c];
                        self.d.accept(w.text());
                        self.layer = self.alpha_layer();
                        self.paint(api, now);
                        return;
                    }
                    let mut k = [Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space }; MAX_KEYS];
                    let n = self.keys(&mut k);
                    if let Some(i) = kbd::hit(&k[..n], x, y) {
                        self.tap_key(api, i, now, motor);
                    }
                }
                Scr::Failed => {
                    if ui::in_rect(x, y, ui::RETRY) {
                        self.start_send(api, now);
                    } else if ui::in_rect(x, y, ui::EDIT) {
                        if self.quick.is_some() {
                            self.quick = None;
                        }
                        self.layer = self.alpha_layer();
                        self.go(api, Scr::Keys, now);
                    }
                }
                Scr::Sending | Scr::Sent => {}
            }
        }

        fn back(&mut self, api: &Api, now: u32) -> bool {
            match self.scr {
                Scr::Inbox => return true,
                Scr::Message | Scr::Failed => self.go(api, Scr::Inbox, now),
                Scr::Read => self.go(api, Scr::Message, now),
                Scr::Keys => self.go(api, Scr::Message, now),
                Scr::Sending => self.go(api, Scr::Message, now),
                Scr::Sent => self.finish_sent(api, now),
            }
            false
        }

        /// Keeps what was just sent under the message it answered, so the message screen reads as a conversation.
        fn remember_reply(&mut self) {
            let mut tmp = [0u8; proto::MINE_MAX];
            let src: &[u8] = match self.quick {
                Some(q) => self.quick_text(q).as_bytes(),
                None => self.d.bytes(),
            };
            let n = src.len().min(proto::MINE_MAX);
            tmp[..n].copy_from_slice(&src[..n]);
            if let Some(i) = self.st.find(self.cur) {
                self.st.items[i].set_mine(&tmp[..n]);
                self.st.items[i].unread = false;
            }
        }

        fn finish_sent(&mut self, api: &Api, now: u32) {
            self.d.clear();
            self.quick = None;
            self.sel = self.sel.min(self.st.len.saturating_sub(1));
            // back to the message: your reply now sits under it
            let next = if self.st.find(self.cur).is_some() { Scr::Message } else { Scr::Inbox };
            self.go(api, next, now);
        }

        /// Milliseconds until the next timer is due, `u32::MAX` when none is.
        fn wait(&self, now: u32, motor: &Motor) -> u32 {
            let mut w = motor.wait().unwrap_or(u32::MAX);
            let mut t = |due: u32| {
                let left = due.wrapping_sub(now) as i32;
                w = w.min(left.max(1) as u32);
            };
            if let Some(h) = self.hello_at {
                t(h);
            }
            if let Some(b) = self.bk_next {
                t(b);
            }
            if self.pressed.is_some() {
                t(self.press_end);
            }
            if matches!(self.scr, Scr::Sent | Scr::Sending) {
                t(self.deadline);
            }
            w
        }
    }

    fn main(api: &'static Api) -> i32 {
        api.own_back(true);
        api.touch_moves(true);
        let mut motor = Motor::new(api);
        let mut app = App {
            st: unsafe { &mut *&raw mut STORE },
            d: unsafe { &mut *&raw mut DRAFT },
            scr: Scr::Inbox,
            sel: 0,
            cur: 0,
            layer: Layer::Lower,
            pressed: None,
            press_end: 0,
            bk_next: None,
            hello_at: Some(api.now()),
            synced: false,
            tries: 0,
            deadline: 0,
            quick: None,
            why: "",
            awake: false,
            carry: None,
            drag: None,
            unconfirmed: false,
            read_off: 0,
        };
        app.paint(api, api.now());
        loop {
            let now = api.now();
            motor.update();
            if app.hello_at.is_some_and(|t| after(now, t)) {
                app.hello(api, now);
                if !app.synced && app.scr == Scr::Inbox && app.st.len == 0 {
                    app.paint(api, now);
                }
            }
            if app.bk_next.is_some_and(|t| after(now, t)) {
                if app.d.pop() {
                    app.bk_next = Some(now.wrapping_add(BACK_REPEAT_MS));
                    let l = app.alpha_layer();
                    if matches!(app.layer, Layer::Lower | Layer::Upper) && l != app.layer {
                        app.layer = l;
                        app.paint(api, now);
                    } else {
                        app.repaint_typing(api);
                        api.show();
                    }
                } else {
                    app.bk_next = None;
                }
            }
            if app.pressed.is_some() && after(now, app.press_end) {
                app.release(api);
            }
            match app.scr {
                Scr::Sent if after(now, app.deadline) => app.finish_sent(api, now),
                Scr::Sending if after(now, app.deadline) => {
                    motor.play(haptic::ALERT);
                    app.why = "No answer from your phone.";
                    app.go(api, Scr::Failed, now);
                }
                _ => {}
            }
            let wait = if app.carry.is_some() { 0 } else { app.wait(now, &motor) };
            let Some(ev) = app.carry.take().or_else(|| api.event(wait)) else { continue };
            let now = api.now();
            match ev.kind {
                MESSAGE => {
                    if app.drain(api, now, &mut motor) {
                        app.paint(api, now);
                    }
                }
                TOUCH_DOWN if app.scr == Scr::Read => {
                    app.drag = Some(Drag { x: ev.x as i32, y: ev.y as i32, step_y: ev.y as i32, moved: false });
                }
                TOUCH_MOVE if app.scr == Scr::Read => {
                    if let Some(mut d) = app.drag.take() {
                        let y = ev.y as i32;
                        if (y - d.y).abs() > 12 {
                            d.moved = true;
                        }
                        // one line per 27 px; dragging up reads further down
                        while d.moved && (d.step_y - y).abs() >= 27 {
                            let up = d.step_y > y;
                            d.step_y += if up { -27 } else { 27 };
                            app.read_to(api, app.read_off as i32 + if up { 1 } else { -1 }, now);
                        }
                        app.drag = Some(d);
                    }
                }
                CROWN if app.scr == Scr::Read => {
                    app.read_to(api, app.read_off as i32 + ev.delta.signum() as i32, now);
                }
                TOUCH_DOWN if app.scr == Scr::Inbox && app.st.len > 0 => {
                    // a tap or a drag: decided when the finger moves or lifts
                    app.drag = Some(Drag { x: ev.x as i32, y: ev.y as i32, step_y: ev.y as i32, moved: false });
                }
                TOUCH_DOWN => app.touch(api, ev.x as i32, ev.y as i32, now, &mut motor),
                TOUCH_MOVE if app.scr == Scr::Inbox => {
                    if let Some(mut d) = app.drag.take() {
                        let y = ev.y as i32;
                        if (y - d.y).abs() > 12 {
                            d.moved = true;
                        }
                        // one card per 46 px of drag; dragging up brings the next message
                        while d.moved && d.step_y - y >= 46 && app.sel + 1 < app.st.len {
                            d.step_y -= 46;
                            app.scroll(api, app.sel + 1, now);
                        }
                        while d.moved && y - d.step_y >= 46 && app.sel > 0 {
                            d.step_y += 46;
                            app.scroll(api, app.sel - 1, now);
                        }
                        if d.moved {
                            d.step_y = d.step_y.clamp(y - 46, y + 46);
                        }
                        app.drag = Some(d);
                    }
                }
                TOUCH_UP => {
                    if let Some(d) = app.drag.take() {
                        if !d.moved {
                            app.touch(api, d.x, d.y, now, &mut motor);
                        }
                    }
                    app.release(api);
                }
                CROWN if app.scr == Scr::Inbox && app.st.len > 0 => {
                    let n = (app.sel as i32 + ev.delta.signum() as i32).clamp(0, app.st.len as i32 - 1) as usize;
                    if n != app.sel {
                        app.scroll(api, n, now);
                    }
                }
                BUTTON => {
                    if app.back(api, now) {
                        return 0;
                    }
                }
                PAUSE => {
                    motor.off();
                    loop {
                        match api.event(u32::MAX).map(|e| e.kind) {
                            Some(RESUME) => break,
                            Some(BUTTON) => return 0,
                            _ => {}
                        }
                    }
                    app.pressed = None;
                    app.bk_next = None;
                    app.synced = false;
                    app.tries = 0;
                    app.hello_at = Some(api.now());
                    app.drain(api, api.now(), &mut motor);
                    app.paint(api, api.now());
                }
                _ => {}
            }
        }
    }
}
