#![cfg_attr(any(target_os = "none", wp2_sim), no_main, cfg_attr(target_os = "none", no_std))]

#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod font;
#[allow(dead_code)]
mod font_data;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod geo;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod glide;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod kbd;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod proto;
#[cfg_attr(not(any(target_os = "none", wp2_sim)), allow(dead_code))]
mod ui;

#[cfg(not(any(target_os = "none", wp2_sim)))]
fn main() {}

#[cfg(any(target_os = "none", wp2_sim))]
mod device {
    use crate::geo::{Scene, View};
    use crate::geo;
    use crate::glide::Glide;
    use crate::kbd::{self, Draft, Key, Kind, Layer, MAX_KEYS};
    use crate::proto::{self, Store};
    use crate::ui;
    #[allow(unused_imports)]
    use crate::geo as _g;
    use cmf_wp2_app::{Api, BUTTON, CROWN, GPS, MESSAGE, PAUSE, RESUME, TOUCH_DOWN, TOUCH_MOVE, TOUCH_UP};
    use cmf_wp2_ui::haptic::{self, Motor};

    cmf_wp2_app::entry!(main);
    cmf_wp2_app::app_icon!();
    cmf_wp2_app::app_features!(cmf_wp2_app::PAGE);

    static mut STORE: Store = Store::new();
    static mut DRAFT: Draft = Draft::new();

    const HELLO_MS: u32 = 4000;
    /// The first few asks come quickly: the phone is usually listening, and one lost ask should not cost seconds.
    const HELLO_FIRST_MS: u32 = 1200;
    /// Following: px per metre in 1/256, crown steps through these.
    const FOLLOW_SCALE: [i32; 3] = [154, 256, 410];
    /// Overview zoom steps on top of the fit-everything scale.
    const OVER_ZOOM: [i32; 6] = [256, 320, 400, 500, 625, 780];
    const PUCK: (i32, i32) = (233, 300);
    const PRESS_MS: u32 = 90;
    /// Least time between two frames of a moving map.
    const FRAME_GAP_MS: u32 = 20;
    const BACK_FIRST_MS: u32 = 450;
    const BACK_REPEAT_MS: u32 = 90;

    fn after(now: u32, t: u32) -> bool {
        (now.wrapping_sub(t) as i32) >= 0
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Scr {
        Places,
        Keys,
        Searching,
        Routing,
        Follow,
        Turn,
        Over,
        Arrived,
        Failed,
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
        layer: Layer,
        pressed: Option<usize>,
        press_end: u32,
        bk_next: Option<u32>,
        /// The list on the watch is search results, not saved places.
        results: bool,
        scr: Scr,
        sel: usize,
        /// Where we are going, for the screens that say so.
        to: [u8; proto::PLACE_MAX],
        to_len: usize,
        zoom: usize,
        over_zoom: usize,
        hello_at: Option<u32>,
        tries: u8,
        awake: bool,
        /// The watch's GPS is on, for the heading (while a trip is shown only: it costs battery).
        gps_on: bool,
        drag: Option<Drag>,
        /// How far a finger has pushed the map from where it follows you, in px.
        pan: (i32, i32),
        pan_drag: Option<PanDrag>,
        /// Where the map is drawn between fixes.
        glide: Glide,
        /// When the next frame of movement is due, while there is movement.
        anim_due: Option<u32>,
        /// The smallest streets are left out while moving, when frames take too long.
        lite: bool,
        /// The turn distance as the phone sent it, which is counted down from.
        turn_dist: u16,
        turn_seen: u8,
        /// When the screen was last touched.
        last_touch: u32,
        /// A touch began at the very edge: a back swipe may follow.
        edge_at: u32,
        /// Where the phone was last asked for roads (metres), and the map set that was current then.
        req: (i32, i32),
        req_map: u8,
    }

    #[derive(Clone, Copy)]
    struct PanDrag {
        x: i32,
        y: i32,
        moved: bool,
        painted: u32,
    }

    impl App {
        fn status(&self) -> &'static str {
            if self.st.synced {
                "Add places in the Watch Companion app on your phone."
            } else if self.tries >= 3 {
                "Can't find the Watch Companion app on your phone. Open it and check Bluetooth and Maps."
            } else {
                "Waiting for your phone..."
            }
        }

        fn driving(&self) -> bool {
            matches!(self.scr, Scr::Follow | Scr::Turn | Scr::Over)
        }

        fn view_follow(&self) -> View {
            let g = &self.glide;
            View::smooth(PUCK.0 + self.pan.0, PUCK.1 + self.pan.1, g.x >> 4, g.y >> 4, g.h, FOLLOW_SCALE[self.zoom])
        }

        /// The whole route (and you) in view, north up; zoomed in from there about your position.
        fn view_over(&self) -> View {
            let (px, py) = (self.glide.x >> 8, self.glide.y >> 8);
            let (mut lx, mut hx, mut ly, mut hy) = (px, px, py, py);
            for p in self.st.live.overview() {
                let (x, y) = (p.0 as i32 * 8, p.1 as i32 * 8);
                (lx, hx, ly, hy) = (lx.min(x), hx.max(x), ly.min(y), hy.max(y));
            }
            let span = (hx - lx).max(hy - ly).max(60);
            let fit = (300 * 256 / span).clamp(6, 1024);
            let k = self.over_zoom;
            let scale = fit * OVER_ZOOM[k] / 256;
            let (ax, ay) = if k == 0 { ((lx + hx) * 8, (ly + hy) * 8) } else { (self.glide.x >> 4, self.glide.y >> 4) };
            View::smooth(233 + self.pan.0, 233 + self.pan.1, ax, ay, 0, scale)
        }

        /// One frame of a moving map: where it is now, then the picture. Asks for another while it moves.
        fn frame(&mut self, api: &Api) {
            let t0 = api.now();
            let moving = self.glide.step(self.st, t0);
            self.paint(api);
            let took = api.now().wrapping_sub(t0);
            // frames that take this long leave no time to glide: draw less, then more again once it stands still
            if took > 280 {
                self.lite = true;
            } else if !moving {
                self.lite = false;
            }
            self.anim_due = if moving && self.pan_drag.is_none() { Some(api.now().wrapping_add(FRAME_GAP_MS)) } else { None };
        }

        /// The middle of what is on the screen, metres. None when the whole route is in view (nothing to ask for).
        fn view_centre(&self) -> Option<(i32, i32)> {
            let here = (self.glide.x >> 8, self.glide.y >> 8);
            match self.scr {
                Scr::Follow if self.pan == (0, 0) => Some(here),
                Scr::Follow => Some(self.view_follow().world(233, 233)),
                Scr::Over if self.over_zoom > 0 => Some(self.view_over().world(233, 233)),
                _ => None,
            }
        }

        /// Asks the phone for roads around where the map is being looked at, once that is somewhere new.
        fn sync_view(&mut self, api: &Api) {
            let Some(c) = self.view_centre() else { return };
            let (dx, dy) = ((c.0 - self.req.0) as i64, (c.1 - self.req.1) as i64);
            if (dx * dx + dy * dy).isqrt() < 150 {
                return;
            }
            let mut b = [0u8; 5];
            if api.send(proto::view(&mut b, c.0, c.1)) == 0 {
                self.req = c;
            }
        }

        /// The phone has sent something while a map is showing.
        fn map_msg(&mut self, api: &Api) {
            self.glide.fix(self.st, api.now());
            if self.st.map_seq != self.req_map {
                // a new map set is centred on you: roads for where you are looking come again if it is elsewhere
                self.req_map = self.st.map_seq;
                self.req = (self.glide.x >> 8, self.glide.y >> 8);
                self.sync_view(api);
            }
            if self.anim_due.is_none() {
                self.anim_due = Some(api.now());
            }
        }

        fn paint(&mut self, api: &Api) {
            if self.st.turn_seq != self.turn_seen {
                self.turn_seen = self.st.turn_seq;
                self.turn_dist = self.st.turn.dist;
            }
            if matches!(self.scr, Scr::Follow | Scr::Over | Scr::Turn) {
                if self.scr == Scr::Turn {
                    self.glide.step(self.st, api.now());
                } else {
                    self.glide.fix(self.st, api.now());
                }
                self.st.turn.dist = self.glide.countdown(self.turn_dist);
            } else {
                self.glide.reset();
            }
            let st = &*self.st;
            match self.scr {
                Scr::Places => ui::places(api, st, self.sel, self.status(), self.results),
                Scr::Keys => {
                    let mut k = [Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space }; MAX_KEYS];
                    let n = kbd::layout(self.layer, &mut k);
                    ui::keyboard(api, &k[..n], self.layer, self.d);
                    ui::round_back(api);
                }
                Scr::Searching => ui::searching(api, self.d.text()),
                Scr::Routing => ui::routing(api, core::str::from_utf8(&self.to[..self.to_len]).unwrap_or("")),
                Scr::Arrived => ui::arrived(api, core::str::from_utf8(&self.to[..self.to_len]).unwrap_or("")),
                Scr::Failed => ui::failed(api, st.arg),
                Scr::Turn => ui::turn_view(api, st),
                Scr::Follow => {
                    let sc = Scene { view: self.view_follow(), geo: &st.live, overview: false, route: true, lite: self.lite, passed: geo::route_passed(st.live.ways(), self.glide.x >> 8, self.glide.y >> 8), dest: st.live.overview().last().map(|p| (p.0 as i32 * 8, p.1 as i32 * 8)), me: st.have_pos.then_some((((PUCK.0 + self.pan.0) * 16, (PUCK.1 + self.pan.1) * 16), 0)) };
                    ui::map(api, &sc);
                    let puck = (PUCK.0 + self.pan.0 - 24, PUCK.1 + self.pan.1 - 24, 48, 48);
                    ui::map_names(api, &sc, 380, &[ui::CHIP, ui::NAV_BTN, (118, 388, 230, 50), puck]);
                    ui::follow_overlay(api, st, self.pan != (0, 0));
                }
                Scr::Over => {
                    let v = self.view_over();
                    let at = v.at16(self.glide.x >> 4, self.glide.y >> 4);
                    let sc = Scene { view: v, geo: &st.live, overview: true, route: true, lite: self.lite, passed: geo::overview_passed(st.live.overview(), self.glide.x >> 8, self.glide.y >> 8), dest: st.live.overview().last().map(|p| (p.0 as i32 * 8, p.1 as i32 * 8)), me: st.have_pos.then_some((at, (self.glide.h + 8) >> 4)) };
                    ui::map(api, &sc);
                    let you = ((at.0 >> 4) - 20, (at.1 >> 4) - 20, 40, 40);
                    ui::map_names(api, &sc, 368, &[(133, 72, 200, 44), ui::NAV_BTN, (381, 141, 38, 38), (103, 378, 260, 58), you]);
                    ui::overview_overlay(api, st);
                }
            }
            if self.scr == Scr::Turn {
                // back button is part of the turn view
            }
            api.show();
        }

        fn go(&mut self, api: &Api, scr: Scr) {
            self.scr = scr;
            self.drag = None;
            self.pan = (0, 0);
            self.pan_drag = None;
            self.pressed = None;
            self.bk_next = None;
            let want = self.driving() || matches!(scr, Scr::Keys | Scr::Searching);
            if want != self.awake {
                api.keep_screen_on(want);
                self.awake = want;
            }
            self.gps_sync(api);
            self.paint(api);
        }

        /// Turns the watch's GPS on while a trip is shown and off otherwise.
        fn gps_sync(&mut self, api: &Api) {
            let want = self.driving();
            if want != self.gps_on {
                // older loaders answer an error: the phone's heading is used then
                api.gps(want);
                self.gps_on = want;
            }
        }

        fn hello(&mut self, api: &Api, now: u32) {
            if self.st.synced {
                self.hello_at = None;
                return;
            }
            let mut b = [0u8; 2];
            let ok = api.send(proto::hello(&mut b)) == 0;
            self.tries = self.tries.saturating_add(1);
            let gap = if self.tries >= 8 { 15000 } else if !ok { 1500 } else if self.tries < 4 { HELLO_FIRST_MS } else { HELLO_MS };
            self.hello_at = Some(now.wrapping_add(gap));
        }

        /// Takes in everything the phone has sent. True when the screen needs a repaint.
        fn drain(&mut self, api: &Api, motor: &mut Motor) -> bool {
            let mut buf = [0u8; 128];
            let mut dirty = false;
            let was = self.st.state;
            let mut forced = false;
            let (kind, angle, name_differs) = (self.st.turn.kind, self.st.turn.angle, self.st.turn.name().len());
            let had_turn = self.st.turn.valid;
            while let Some(m) = api.recv(&mut buf) {
                let Some(h) = proto::parse(m) else { continue };
                // a search can start and finish between two looks at the state: its end still counts as a change
                forced |= matches!(h, proto::Host::State { state: proto::ST_SEARCHING | proto::ST_RESULTS, .. });
                dirty |= self.st.apply(&h);
            }
            if self.st.state != was || forced {
                match self.st.state {
                    proto::ST_IDLE => {
                        self.results = false;
                        if self.scr != Scr::Places && self.scr != Scr::Keys {
                            self.scr = Scr::Places;
                        }
                    }
                    proto::ST_SEARCHING => {
                        if self.scr == Scr::Keys || self.scr == Scr::Places {
                            self.scr = Scr::Searching;
                        }
                    }
                    proto::ST_RESULTS => match self.st.arg {
                        2 => {
                            self.st.arg = 2;
                            motor.play(haptic::ALERT);
                            self.scr = Scr::Failed;
                        }
                        _ => {
                            self.results = true;
                            self.sel = 0;
                            if self.scr == Scr::Searching {
                                self.scr = Scr::Places;
                            }
                        }
                    },
                    proto::ST_ROUTING => self.scr = Scr::Routing,
                    proto::ST_DRIVING | proto::ST_REROUTING => {
                        if !self.driving() {
                            self.scr = Scr::Follow;
                        }
                    }
                    proto::ST_ARRIVED => {
                        motor.play(haptic::DONE);
                        self.scr = Scr::Arrived;
                    }
                    proto::ST_FAILED => {
                        motor.play(haptic::ALERT);
                        self.scr = Scr::Failed;
                    }
                    _ => {}
                }
                let want = self.driving() || matches!(self.scr, Scr::Keys | Scr::Searching);
                if want != self.awake {
                    api.keep_screen_on(want);
                    self.awake = want;
                }
                self.gps_sync(api);
                dirty = true;
            }
            // the first instruction of a trip gets the full buzz; after that a new one is one short tick
            let t = &self.st.turn;
            if self.driving() && t.valid && (t.kind != kind || t.angle != angle || t.name().len() != name_differs) {
                motor.play(if had_turn { haptic::TICK } else { haptic::ALERT });
            }
            self.sel = self.sel.min(self.st.n_places.saturating_sub(1));
            dirty
        }

        fn go_to(&mut self, api: &Api, i: usize) {
            let name = self.st.places[i].name().as_bytes();
            let n = name.len().min(self.to.len());
            self.to[..n].copy_from_slice(&name[..n]);
            self.to_len = n;
            let mut b = [0u8; 2];
            api.send(proto::go(&mut b, i as u8));
            self.scr = Scr::Routing;
            self.paint(api);
        }

        fn stop_trip(&mut self, api: &Api) {
            let mut b = [0u8; 2];
            api.send(proto::stop(&mut b));
            self.st.state = proto::ST_IDLE;
            self.st.have_pos = false;
            self.st.have_stats = false;
            self.st.turn.valid = false;
            self.st.then.valid = false;
            self.go(api, Scr::Places);
        }

        fn touch(&mut self, api: &Api, x: i32, y: i32, motor: &mut Motor) {
            match self.scr {
                Scr::Places => {
                    if ui::in_rect(x, y, ui::search_rect(self.st.n_places)) {
                        motor.play(haptic::TICK);
                        self.d.clear();
                        self.layer = Layer::Lower;
                        self.go(api, Scr::Keys);
                    } else if let Some((i, focus)) = ui::places_hit(self.st.n_places, self.sel, x, y) {
                        motor.play(haptic::TICK);
                        if focus {
                            self.go_to(api, i);
                        } else {
                            self.sel = i;
                            self.paint(api);
                        }
                    }
                }
                Scr::Follow => {
                    if self.st.turn.valid && ui::in_rect(x, y, ui::CHIP) {
                        motor.play(haptic::TICK);
                        self.go(api, Scr::Turn);
                    } else if ui::in_rect(x, y, ui::NAV_BTN) {
                        motor.play(haptic::TICK);
                        if self.pan != (0, 0) {
                            // pushed away from you: the button brings you back
                            self.pan = (0, 0);
                            self.paint(api);
                            self.sync_view(api);
                        } else {
                            self.over_zoom = 0;
                            self.go(api, Scr::Over);
                        }
                    }
                }
                Scr::Over => {
                    if ui::in_rect(x, y, ui::NAV_BTN) {
                        motor.play(haptic::TICK);
                        self.go(api, Scr::Follow);
                    }
                }
                Scr::Turn => {
                    if ui::in_rect(x, y, ui::BACK) {
                        motor.play(haptic::TICK);
                        self.go(api, Scr::Follow);
                    }
                }
                Scr::Arrived | Scr::Failed => {
                    if ui::in_rect(x, y, ui::DONE_BTN) {
                        motor.play(haptic::TICK);
                        self.stop_trip(api);
                    }
                }
                Scr::Keys => {
                    if ui::in_rect(x, y, ui::BACK) {
                        motor.play(haptic::TICK);
                        self.go(api, Scr::Places);
                        return;
                    }
                    let mut k = [Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space }; MAX_KEYS];
                    let n = kbd::layout(self.layer, &mut k);
                    if let Some(i) = kbd::hit(&k[..n], x, y) {
                        self.tap_key(api, &k, i, motor);
                    }
                }
                Scr::Routing | Scr::Searching => {}
            }
        }

        fn tap_key(&mut self, api: &Api, k: &[Key; MAX_KEYS], idx: usize, motor: &mut Motor) {
            let before = self.layer;
            motor.play(haptic::TICK);
            match k[idx].kind {
                Kind::Char(c) => {
                    self.d.push(c);
                }
                Kind::Space => {
                    // no leading or doubled spaces in a search
                    if !self.d.is_empty() && !self.d.text().ends_with(' ') {
                        self.d.push(b' ');
                    }
                }
                Kind::Back => {
                    self.d.pop();
                    self.bk_next = Some(api.now().wrapping_add(BACK_FIRST_MS));
                }
                Kind::Shift => {
                    self.layer = if self.layer == Layer::Upper { Layer::Lower } else { Layer::Upper };
                }
                Kind::Layer(to) => self.layer = to,
                Kind::Send => {
                    if !self.d.is_empty() {
                        return self.search(api);
                    }
                    return;
                }
            }
            // a capital is for one letter
            if matches!(k[idx].kind, Kind::Char(_)) && self.layer == Layer::Upper {
                self.layer = Layer::Lower;
            }
            if self.layer != before || matches!(k[idx].kind, Kind::Layer(_)) {
                self.paint(api);
                return;
            }
            self.pressed = Some(idx);
            self.press_end = api.now().wrapping_add(PRESS_MS);
            ui::key(api, &k[idx], self.layer, true);
            ui::field(api, self.d);
            ui::round_back(api);
            api.show();
        }

        fn release(&mut self, api: &Api) {
            self.bk_next = None;
            if let Some(i) = self.pressed.take() {
                let mut k = [Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space }; MAX_KEYS];
                let n = kbd::layout(self.layer, &mut k);
                if i < n {
                    ui::key(api, &k[i], self.layer, false);
                    api.show();
                }
            }
        }

        fn search(&mut self, api: &Api) {
            // trailing space is noise
            while self.d.text().ends_with(' ') {
                self.d.pop();
            }
            let mut b = [0u8; 1 + proto::QUERY_MAX];
            let n = proto::query(&mut b, self.d.bytes());
            api.send(&b[..n]);
            self.go(api, Scr::Searching);
        }

        /// The back swipe or button. True leaves the app.
        fn back(&mut self, api: &Api) -> bool {
            match self.scr {
                Scr::Places if self.results => {
                    // back to the saved places: the phone sends them again
                    self.results = false;
                    self.st.n_places = 0;
                    let mut b = [0u8; 1 + proto::QUERY_MAX];
                    let n = proto::query(&mut b, b"");
                    api.send(&b[..n]);
                    self.paint(api);
                }
                Scr::Places => return true,
                Scr::Keys | Scr::Searching => self.go(api, Scr::Places),
                Scr::Turn | Scr::Over => self.go(api, Scr::Follow),
                Scr::Follow | Scr::Routing | Scr::Arrived | Scr::Failed => self.stop_trip(api),
            }
            false
        }

        fn crown(&mut self, api: &Api, delta: i32) {
            let up = delta > 0;
            // a finger on the glass can show up as crown turns: only the real crown zooms the map
            let touched = self.pan_drag.is_some() || api.now().wrapping_sub(self.last_touch) < 500;
            match self.scr {
                Scr::Places if self.st.n_places > 0 => {
                    let n = (self.sel as i32 + delta.signum()).clamp(0, self.st.n_places as i32 - 1) as usize;
                    if n != self.sel {
                        self.sel = n;
                        self.paint(api);
                    }
                }
                Scr::Follow if !touched => {
                    let z = (self.zoom as i32 + if up { 1 } else { -1 }).clamp(0, FOLLOW_SCALE.len() as i32 - 1) as usize;
                    if z != self.zoom {
                        self.zoom = z;
                        self.paint(api);
                    }
                }
                Scr::Over if !touched => {
                    let z = (self.over_zoom as i32 + if up { 1 } else { -1 }).clamp(0, OVER_ZOOM.len() as i32 - 1) as usize;
                    if z != self.over_zoom {
                        self.over_zoom = z;
                        self.paint(api);
                        self.sync_view(api);
                    }
                }
                _ => {}
            }
        }
    }

    fn main(api: &'static Api) -> i32 {
        api.own_back(true);
        api.touch_moves(true);
        let mut motor = Motor::new(api);
        let mut app = App {
            st: unsafe { &mut *&raw mut STORE },
            d: unsafe { &mut *&raw mut DRAFT },
            layer: Layer::Lower,
            pressed: None,
            press_end: 0,
            bk_next: None,
            results: false,
            scr: Scr::Places,
            sel: 0,
            to: [0; proto::PLACE_MAX],
            to_len: 0,
            zoom: 1,
            over_zoom: 0,
            hello_at: Some(api.now()),
            tries: 0,
            awake: false,
            gps_on: false,
            drag: None,
            pan: (0, 0),
            pan_drag: None,
            glide: Glide::new(),
            anim_due: None,
            lite: false,
            turn_dist: 0,
            turn_seen: 0,
            last_touch: 0,
            edge_at: 0,
            req: (0, 0),
            req_map: 0,
        };
        app.paint(api);
        loop {
            let now = api.now();
            motor.update();
            if app.hello_at.is_some_and(|t| after(now, t)) {
                app.hello(api, now);
                if !app.st.synced && app.scr == Scr::Places {
                    app.paint(api);
                }
            }
            if app.bk_next.is_some_and(|t| after(now, t)) {
                if app.d.pop() {
                    app.bk_next = Some(now.wrapping_add(BACK_REPEAT_MS));
                    ui::field(api, app.d);
                    ui::round_back(api);
                    api.show();
                } else {
                    app.bk_next = None;
                }
            }
            if app.pressed.is_some() && after(now, app.press_end) {
                app.release(api);
            }
            if app.anim_due.is_some_and(|t| after(now, t)) {
                if matches!(app.scr, Scr::Follow | Scr::Over) {
                    app.frame(api);
                } else {
                    app.anim_due = None;
                }
            }
            let mut wait = motor.wait().unwrap_or(u32::MAX);
            for due in [app.hello_at, app.bk_next, app.pressed.map(|_| app.press_end), app.anim_due].into_iter().flatten() {
                wait = wait.min((due.wrapping_sub(now) as i32).max(1) as u32);
            }
            let Some(ev) = api.event(wait) else { continue };
            if matches!(ev.kind, TOUCH_DOWN | TOUCH_MOVE | TOUCH_UP) {
                app.last_touch = api.now();
            }
            match ev.kind {
                MESSAGE => {
                    if app.drain(api, &mut motor) {
                        if matches!(app.scr, Scr::Follow | Scr::Over) {
                            // the next frame draws it, from where the map was
                            app.map_msg(api);
                        } else {
                            app.paint(api);
                        }
                    }
                }
                TOUCH_DOWN if app.scr == Scr::Places && app.st.n_places > 0 => {
                    app.drag = Some(Drag { x: ev.x as i32, y: ev.y as i32, step_y: ev.y as i32, moved: false });
                }
                TOUCH_DOWN if matches!(app.scr, Scr::Follow | Scr::Over) => {
                    if ev.x < 44 {
                        app.edge_at = api.now();
                    }
                    app.pan_drag = Some(PanDrag { x: ev.x as i32, y: ev.y as i32, moved: false, painted: api.now() });
                }
                TOUCH_DOWN => app.touch(api, ev.x as i32, ev.y as i32, &mut motor),
                TOUCH_MOVE if matches!(app.scr, Scr::Follow | Scr::Over) => {
                    if let Some(mut d) = app.pan_drag.take() {
                        let (x, y) = (ev.x as i32, ev.y as i32);
                        if !d.moved && (x - d.x).abs().max((y - d.y).abs()) > 10 {
                            d.moved = true;
                            // the 10 px that decided it is not lost
                        }
                        if d.moved {
                            app.pan = ((app.pan.0 + x - d.x).clamp(-420, 420), (app.pan.1 + y - d.y).clamp(-420, 420));
                            d.x = x;
                            d.y = y;
                            // a redraw takes a moment: follow the finger at a steady pace, not once per event
                            let now = api.now();
                            if now.wrapping_sub(d.painted) >= 100 {
                                d.painted = now;
                                app.paint(api);
                            }
                        }
                        app.pan_drag = Some(d);
                    }
                }
                TOUCH_MOVE if app.scr == Scr::Places => {
                    if let Some(mut d) = app.drag.take() {
                        let y = ev.y as i32;
                        if (y - d.y).abs() > 12 {
                            d.moved = true;
                        }
                        // one place per 46 px of drag
                        while d.moved && d.step_y - y >= 46 && app.sel + 1 < app.st.n_places {
                            d.step_y -= 46;
                            app.sel += 1;
                            app.paint(api);
                        }
                        while d.moved && y - d.step_y >= 46 && app.sel > 0 {
                            d.step_y += 46;
                            app.sel -= 1;
                            app.paint(api);
                        }
                        if d.moved {
                            d.step_y = d.step_y.clamp(y - 46, y + 46);
                        }
                        app.drag = Some(d);
                    }
                }
                TOUCH_UP if app.pan_drag.is_some() => {
                    let d = app.pan_drag.take().unwrap_or(PanDrag { x: 0, y: 0, moved: false, painted: 0 });
                    if d.moved {
                        app.paint(api);
                        app.sync_view(api);
                    } else {
                        app.touch(api, d.x, d.y, &mut motor);
                    }
                }
                TOUCH_UP => {
                    app.release(api);
                    if let Some(d) = app.drag.take() {
                        if !d.moved {
                            app.touch(api, d.x, d.y, &mut motor);
                        }
                    }
                }
                CROWN => app.crown(api, ev.delta as i32),
                GPS => {
                    if let Some(f) = api.gps_fix() {
                        if f.fix > 0 {
                            app.glide.course.feed(f.lat_e7, f.lon_e7, api.now());
                            if matches!(app.scr, Scr::Follow | Scr::Over) && app.anim_due.is_none() {
                                app.anim_due = Some(api.now());
                            }
                        }
                    }
                }
                BUTTON => {
                    // a swipe in from the edge is the back gesture: on the map it is more likely a slip than a wish to stop
                    let now = api.now();
                    if matches!(app.scr, Scr::Follow | Scr::Over)
                        && (now.wrapping_sub(app.last_touch) < 700 || now.wrapping_sub(app.edge_at) < 1500 || app.pan_drag.is_some())
                    {
                        continue;
                    }
                    if app.back(api) {
                        return 0;
                    }
                }
                PAUSE => {
                    motor.off();
                    loop {
                        match api.event(u32::MAX).map(|e| e.kind) {
                            Some(RESUME) => {
                                app.gps_on = false; // the loader turned it off for the pause
                                app.gps_sync(api);
                                break;
                            }
                            Some(BUTTON) => return 0,
                            _ => {}
                        }
                    }
                    app.st.synced = false;
                    app.tries = 0;
                    app.hello_at = Some(api.now());
                    app.drain(api, &mut motor);
                    app.paint(api);
                }
                _ => {}
            }
        }
    }
}
