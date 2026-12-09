//! Раскладка окна настроек: из черновика и размеров собирает список элементов (прямоугольники в px).

use super::paint::{ACCENT, FG, MUTED, PLACE, SEC, SOFT};
use super::*;
use crate::i18n::LangPref;

pub const F13: u8 = 0;
pub const F12: u8 = 1;
pub const F18B: u8 = 2;
pub const F11B: u8 = 3;
pub const F13B: u8 = 4;

/// Размеры в единицах 96 dpi.
pub const W_LOGIC: i32 = 640;
pub const H_LOGIC: i32 = 480;
pub const RAIL_W: i32 = 168;
pub const RAIL_ITEM: i32 = 34;
pub const BAND: i32 = 66;
pub const BAR: i32 = 44;
const LX: i32 = RAIL_W + 20;
const RX: i32 = W_LOGIC - 20;
const CW: i32 = RX - LX;
pub const ROWS_ADDED: usize = 2;
/// Видимых строк «Запущенных программ» - от 2 до этого числа, сколько влезает над подвалом.
pub const ROWS_RUN: usize = 3;
pub const LIST_ROW: i32 = 26;
pub const LINK: &str = "github.com/69666/oledoff";

/// Кнопки языка; подписи не переводятся.
pub const LANGS: [(&str, LangPref, Lang); 3] = [
    ("RU", LangPref::Ru, Lang::Ru),
    ("EN", LangPref::En, Lang::En),
    ("中文", LangPref::Zh, Lang::Zh),
];

const SECS: [S; 7] = [
    S::SecScreen,
    S::SecBattery,
    S::SecMouse,
    S::SecKeep,
    S::SecPanel,
    S::SecDot,
    S::SecApp,
];
/// Номер раздела красной точки.
pub const SEC_DOT: u8 = 5;
pub const SEC_KEEP: u8 = 3;

/// Видимые разделы по порядку: красная точка есть, только если рядом LedDot.exe.
pub fn sections(led: bool) -> Vec<u8> {
    (0..7).filter(|&s| led || s != SEC_DOT).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Num {
    Dim,
    Black,
    Fade,
    BatDim,
    BatBlack,
    NightFrom,
    NightTo,
    NightDim,
    NightBlack,
    GuardPx,
    CornerHold,
}

impl Num {
    /// (min, max, шаг стрелок).
    pub fn range(self) -> (i64, i64, i64) {
        match self {
            Num::Dim | Num::BatDim | Num::NightDim => (5, 600, 1),
            Num::Black | Num::BatBlack | Num::NightBlack => (5, 1800, 5),
            Num::Fade => (0, 3000, 50),
            Num::NightFrom | Num::NightTo => (0, 1439, 15),
            Num::GuardPx => (10, 2000, 10),
            Num::CornerHold => (100, 10000, 100),
        }
    }

    pub fn is_time(self) -> bool {
        matches!(self, Num::NightFrom | Num::NightTo)
    }

    pub fn unit(self) -> S {
        match self {
            Num::Fade | Num::CornerHold => S::UnitMs,
            Num::GuardPx => S::UnitPx,
            _ => S::UnitSec,
        }
    }

    pub fn get(self, d: &Draft) -> i64 {
        let c = &d.cfg;
        (match self {
            Num::Dim => c.dim_after_s,
            Num::Black => c.black_after_s,
            Num::Fade => c.fade_ms,
            Num::BatDim => c.battery_dim_after_s,
            Num::BatBlack => c.battery_black_after_s,
            Num::NightFrom => c.night_from,
            Num::NightTo => c.night_to,
            Num::NightDim => c.night_dim_after_s,
            Num::NightBlack => c.night_black_after_s,
            Num::GuardPx => c.mouse_guard_px,
            Num::CornerHold => c.corner_hold_ms,
        }) as i64
    }

    pub fn set(self, d: &mut Draft, v: i64) {
        let v = v as u32;
        let c = &mut d.cfg;
        match self {
            Num::Dim => c.dim_after_s = v,
            Num::Black => c.black_after_s = v,
            Num::Fade => c.fade_ms = v,
            Num::BatDim => c.battery_dim_after_s = v,
            Num::BatBlack => c.battery_black_after_s = v,
            Num::NightFrom => c.night_from = v,
            Num::NightTo => c.night_to = v,
            Num::NightDim => c.night_dim_after_s = v,
            Num::NightBlack => c.night_black_after_s = v,
            Num::GuardPx => c.mouse_guard_px = v,
            Num::CornerHold => c.corner_hold_ms = v,
        }
    }

    pub fn text(self, d: &Draft) -> String {
        let v = self.get(d);
        if self.is_time() {
            hhmm_text(v as u32)
        } else {
            v.to_string()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sl {
    Level,
    NightLevel,
    TbLevel,
}

impl Sl {
    pub fn get(self, d: &Draft) -> u32 {
        match self {
            Sl::Level => d.cfg.dim_level_pct,
            Sl::NightLevel => d.cfg.night_level_pct,
            Sl::TbLevel => d.cfg.taskbar_level_pct,
        }
    }

    pub fn set(self, d: &mut Draft, v: u32) {
        match self {
            Sl::Level => d.cfg.dim_level_pct = v,
            Sl::NightLevel => d.cfg.night_level_pct = v,
            Sl::TbLevel => d.cfg.taskbar_level_pct = v,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pl {
    Lock,
    BatOn,
    NightOn,
    Guard,
    CornerOn,
    Full,
    Video,
    Sound,
    TbOn,
    Peek,
    Icons,
    RdStart,
    RdWake,
    Auto,
    Tray,
    Pause,
}

impl Pl {
    pub fn get(self, d: &Draft, rd: reddot::TaskState) -> bool {
        let c = &d.cfg;
        match self {
            Pl::Lock => c.lock_on_black,
            Pl::BatOn => c.battery_times,
            Pl::NightOn => c.night,
            Pl::Guard => c.mouse_guard,
            Pl::CornerOn => c.corner != Corner::None,
            Pl::Full => c.exclude_fullscreen,
            Pl::Video => c.respect_display_requests,
            Pl::Sound => c.sound_keeps_on,
            Pl::TbOn => c.taskbar_dim,
            Pl::Peek => c.taskbar_hide_peek,
            Pl::Icons => c.desktop_icons_hide,
            Pl::RdStart => rd.start,
            Pl::RdWake => rd.wake,
            Pl::Auto => d.autostart,
            Pl::Tray => c.tray_icon,
            Pl::Pause => d.paused,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Id {
    None,
    Rail(u8),
    Now,
    Num(Num),
    Slider(Sl),
    Pill(Pl),
    Screen(u8),
    Corner(u8),
    LookWin(u8),
    LookDesk(u8),
    Led(u8),
    Lang(u8),
    Hotkey,
    Link,
    Reset,
    ResetYes,
    ResetNo,
    ListDel(u16),
    ListAdd(u16),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    /// Текст акцентом, рамка обычная.
    Accent,
    /// Кнопка-выбор: выбранная - галочка и текст акцентом.
    Choice(bool),
    Shield,
    /// Без рамки (строки списков).
    Flat,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Rail {
        icon: u8,
        active: bool,
    },
    Text {
        font: u8,
        color: u32,
        right: bool,
        wrap: bool,
    },
    Line(u32),
    Pill(bool),
    Slider {
        lo: i32,
        hi: i32,
        val: i32,
    },
    Field {
        active: bool,
    },
    Btn(Style),
    Box,
    Link,
    /// Полоса прокрутки списка.
    Thumb,
    /// Невидимая зона всплывающей подсказки.
    Zone,
}

pub struct El {
    pub id: Id,
    pub kind: Kind,
    pub r: [i32; 4],
    pub on: bool,
    pub text: String,
    pub tip: Option<S>,
}

pub struct In<'a> {
    pub d: &'a Draft,
    pub lang: Lang,
    pub sec: u8,
    pub led: bool,
    pub screens: &'a [ScreenInfo],
    /// Запущенные программы, уже без внесённых в список.
    pub running: &'a [String],
    pub scroll: [usize; 2],
    pub rd: reddot::TaskState,
    pub rd_busy: bool,
    pub reset_ask: bool,
    pub note: &'a str,
    pub note_red: bool,
    pub edit: Option<(Num, &'a str)>,
    pub capture: bool,
    pub dpi: u32,
    pub m: &'a dyn Fn(&str, u8) -> i32,
    /// Сколько строк займёт текст шрифта в заданной ширине.
    pub lines: &'a dyn Fn(&str, u8, i32) -> i32,
    /// Высота строки шрифта в пикселях (по метрикам шрифта, не по масштабу).
    pub line_h: &'a dyn Fn(u8) -> i32,
}

enum Ctl {
    Pill(Pl),
    Slider(Sl),
    Num(Num),
    Span,
    Btns(Vec<(Id, String, Style)>),
    Value(String),
    Hotkey,
    Link,
}

struct L<'a> {
    i: &'a In<'a>,
    els: Vec<El>,
    y: i32,
    first: bool,
}

pub fn build(i: &In) -> Vec<El> {
    let mut l = L {
        i,
        els: Vec::new(),
        y: 0,
        first: true,
    };
    l.rail();
    l.head();
    l.y = l.s(BAND + 8);
    match i.sec {
        0 => l.sec_screen(),
        1 => l.sec_battery(),
        2 => l.sec_mouse(),
        3 => l.sec_keep(),
        4 => l.sec_panel(),
        5 => l.sec_dot(),
        _ => l.sec_app(),
    }
    l.bar();
    l.els
}

impl<'a> L<'a> {
    fn s(&self, v: i32) -> i32 {
        sc(v, self.i.dpi)
    }

    fn t(&self, id: S) -> &'static str {
        tr(self.i.lang, id)
    }

    fn m(&self, t: &str, f: u8) -> i32 {
        (self.i.m)(t, f)
    }

    fn push(&mut self, id: Id, kind: Kind, r: [i32; 4], on: bool, text: &str) {
        self.els.push(El {
            id,
            kind,
            r,
            on,
            text: text.to_string(),
            tip: None,
        });
    }

    fn txt(&mut self, text: &str, font: u8, color: u32, r: [i32; 4], right: bool, wrap: bool) {
        self.push(
            Id::None,
            Kind::Text {
                font,
                color,
                right,
                wrap,
            },
            r,
            true,
            text,
        );
    }

    fn rail(&mut self) {
        let secs = sections(self.i.led);
        for (pos, &sec) in secs.iter().enumerate() {
            let r = [
                0,
                pos as i32 * self.s(RAIL_ITEM),
                self.s(RAIL_W),
                self.s(RAIL_ITEM),
            ];
            self.push(
                Id::Rail(sec),
                Kind::Rail {
                    icon: sec,
                    active: sec == self.i.sec,
                },
                r,
                true,
                self.t(SECS[sec as usize]),
            );
        }
    }

    fn head(&mut self) {
        let (title, sub) = match self.i.sec {
            0 => (S::TitleScreen, Some(S::SubScreen)),
            1 => (S::SecBattery, Some(S::SubBattery)),
            2 => (S::SecMouse, None),
            3 => (S::TitleKeep, Some(S::SubKeep)),
            4 => (S::TitlePanel, None),
            5 => (S::TitleDot, None),
            _ => (S::SecApp, None),
        };
        let w = self.s(CW);
        let x = self.s(LX);
        let tw = if self.i.sec == 0 { w - self.s(140) } else { w };
        self.txt(
            self.t(title),
            F18B,
            FG,
            [x, self.s(14), tw, self.s(26)],
            false,
            false,
        );
        if let Some(sub) = sub {
            self.txt(
                self.t(sub),
                F12,
                MUTED,
                [x, self.s(42), w, self.s(16)],
                false,
                false,
            );
        }
    }

    fn bar(&mut self) {
        let h = self.s(BAR);
        let top = self.s(H_LOGIC) - h;
        let bh = self.s(26);
        let by = top + (h - bh) / 2;
        let x = self.s(LX);
        let right = self.s(RX);
        if self.i.reset_ask {
            let (yes, no) = (self.t(S::Yes), self.t(S::No));
            let wy = (self.m(yes, F13) + self.s(28)).max(self.s(52));
            let wn = (self.m(no, F13) + self.s(28)).max(self.s(52));
            let gap = self.s(6);
            self.push(
                Id::ResetYes,
                Kind::Btn(Style::Plain),
                [right - wn - gap - wy, by, wy, bh],
                true,
                yes,
            );
            self.push(
                Id::ResetNo,
                Kind::Btn(Style::Plain),
                [right - wn, by, wn, bh],
                true,
                no,
            );
            let q = self.t(S::ResetAsk);
            let qw = self.m(q, F13);
            let qx = right - wn - gap - wy - self.s(12) - qw;
            self.txt(q, F13, FG, [qx, by, qw + 2, bh], false, false);
            return;
        }
        let rb = self.t(S::ResetBtn);
        let rw = self.m(rb, F13) + self.s(28);
        self.push(
            Id::Reset,
            Kind::Btn(Style::Plain),
            [right - rw, by, rw, bh],
            true,
            rb,
        );
        let nw = right - rw - self.s(12) - x;
        let color = if self.i.note_red { ACCENT } else { MUTED };
        let nh = self.s(32);
        self.txt(
            self.i.note,
            F12,
            color,
            [x, top + (h - nh) / 2, nw, nh],
            false,
            true,
        );
    }

    // ----- примитивы раскладки

    fn width(&self, c: &Ctl) -> i32 {
        match c {
            Ctl::Pill(_) => self.s(36),
            Ctl::Slider(_) => self.s(14 + 120 + 10 + 40),
            Ctl::Num(n) => {
                self.s(if n.is_time() { 52 } else { 56 })
                    + self.s(6)
                    + self.m(self.t(n.unit()), F13)
            }
            Ctl::Span => {
                self.m(self.t(S::NightFrom), F13)
                    + self.m(self.t(S::NightTo), F13)
                    + self.s(52 * 2 + 6 * 2 + 10)
            }
            Ctl::Btns(v) => {
                v.iter().map(|(_, t, st)| self.btn_w(t, *st)).sum::<i32>()
                    + self.s(6) * (v.len() as i32 - 1).max(0)
            }
            Ctl::Value(t) => self.m(t, F13),
            Ctl::Hotkey => self.s(180),
            Ctl::Link => self.m(LINK, F13),
        }
    }

    fn btn_w(&self, t: &str, st: Style) -> i32 {
        let (pad, extra) = match st {
            Style::Choice(_) => (24, 14),
            Style::Shield => (28, 20),
            _ => (28, 0),
        };
        (self.m(t, F13) + self.s(pad) + self.s(extra)).max(self.s(60))
    }

    /// Сколько строк займут кнопки, если переносить их в ширине `maxw`.
    fn btn_lines(&self, v: &[(Id, String, Style)], maxw: i32) -> i32 {
        let (mut x, mut lines) = (0, 1);
        for (_, t, st) in v {
            let w = self.btn_w(t, *st);
            if x > 0 && x + w > maxw {
                lines += 1;
                x = 0;
            }
            x += w + self.s(6);
        }
        lines
    }

    fn place(&mut self, c: &Ctl, x: i32, yc: i32, on: bool, wrap_w: i32) {
        let d = self.i.d;
        match c {
            Ctl::Pill(p) => {
                let (w, h) = (self.s(36), self.s(20));
                let v = p.get(d, self.i.rd);
                self.push(Id::Pill(*p), Kind::Pill(v), [x, yc - h / 2, w, h], on, "");
            }
            Ctl::Slider(sl) => {
                let (w, h) = (self.s(14 + 120), self.s(22));
                let v = sl.get(d) as i32;
                self.push(
                    Id::Slider(*sl),
                    Kind::Slider {
                        lo: 10,
                        hi: 90,
                        val: v,
                    },
                    [x, yc - h / 2, w, h],
                    on,
                    "",
                );
                let tw = self.s(40);
                let col = if on { MUTED } else { PLACE };
                let r = [x + w + self.s(10), yc - self.s(10), tw, self.s(20)];
                self.txt(&format!("{v} %"), F13, col, r, true, false);
            }
            Ctl::Num(n) => {
                let fw = self.s(if n.is_time() { 52 } else { 56 });
                let unit = self.t(n.unit());
                let uw = self.m(unit, F13);
                let (h, gap) = (self.s(24), self.s(6));
                self.field(*n, [x, yc - h / 2, fw, h], on);
                let col = if on { SEC } else { PLACE };
                self.txt(
                    unit,
                    F13,
                    col,
                    [x + fw + gap, yc - self.s(10), uw + 2, self.s(20)],
                    false,
                    false,
                );
            }
            Ctl::Span => {
                let (fw, h, g) = (self.s(52), self.s(24), self.s(6));
                let (a, b) = (self.t(S::NightFrom), self.t(S::NightTo));
                let (aw, bw) = (self.m(a, F13), self.m(b, F13));
                let col = if on { SEC } else { PLACE };
                let mut x = x;
                self.txt(
                    a,
                    F13,
                    col,
                    [x, yc - self.s(10), aw + 2, self.s(20)],
                    false,
                    false,
                );
                x += aw + g;
                self.field(Num::NightFrom, [x, yc - h / 2, fw, h], on);
                x += fw + self.s(10);
                self.txt(
                    b,
                    F13,
                    col,
                    [x, yc - self.s(10), bw + 2, self.s(20)],
                    false,
                    false,
                );
                x += bw + g;
                self.field(Num::NightTo, [x, yc - h / 2, fw, h], on);
            }
            Ctl::Btns(v) => {
                let (mut bx, mut yc) = (x, yc);
                let h = self.s(26);
                for (id, t, st) in v {
                    let w = self.btn_w(t, *st);
                    if bx > x && bx + w > x + wrap_w {
                        bx = x;
                        yc += h + self.s(6);
                    }
                    self.push(*id, Kind::Btn(*st), [bx, yc - h / 2, w, h], on, t);
                    bx += w + self.s(6);
                }
            }
            Ctl::Value(t) => {
                let w = self.m(t, F13);
                self.txt(
                    t,
                    F13,
                    if on { FG } else { PLACE },
                    [x, yc - self.s(10), w + 2, self.s(20)],
                    false,
                    false,
                );
            }
            Ctl::Hotkey => {
                let (w, h) = (self.s(180), self.s(26));
                let text = if self.i.capture {
                    self.t(S::HkPress).to_string()
                } else {
                    d.cfg
                        .hotkey
                        .map_or_else(|| self.t(S::HkOff).to_string(), hotkey_text)
                };
                self.push(
                    Id::Hotkey,
                    Kind::Field {
                        active: self.i.capture,
                    },
                    [x, yc - h / 2, w, h],
                    on,
                    &text,
                );
            }
            Ctl::Link => {
                let w = self.m(LINK, F13);
                self.push(
                    Id::Link,
                    Kind::Link,
                    [x, yc - self.s(10), w + 2, self.s(20)],
                    on,
                    LINK,
                );
            }
        }
    }

    fn field(&mut self, n: Num, r: [i32; 4], on: bool) {
        let (active, text) = match self.i.edit {
            Some((e, buf)) if e == n => (true, buf.to_string()),
            _ => (false, n.text(self.i.d)),
        };
        self.push(Id::Num(n), Kind::Field { active }, r, on, &text);
    }

    fn row(&mut self, label: &str, desc: Option<String>, tip: Option<S>, on: bool, ctl: Ctl) {
        let i = self.i;
        let (pad, lh, dh) = (
            self.s(7),
            self.s(17).max((i.line_h)(F13)),
            self.s(15).max((i.line_h)(F12)),
        );
        let full = self.s(CW);
        let cw = self.width(&ctl);
        let avail = full - cw - self.s(16);
        let mut stacked = self.m(label, F13) > avail;
        let mut dl = 0;
        if let Some(d) = &desc {
            dl = (i.lines)(d, F12, if stacked { full } else { avail });
            if !stacked && dl > 2 {
                stacked = true;
                dl = (i.lines)(d, F12, full);
            }
            dl = dl.min(2);
        }
        let top = self.y;
        if !self.first {
            let lx = self.s(LX);
            self.push(Id::None, Kind::Line(SOFT), [lx, top, full, 1], true, "");
        }
        self.first = false;
        let (rh, yc, tw) = if stacked {
            let th = pad + lh + dl * dh;
            let n = match &ctl {
                Ctl::Btns(v) => self.btn_lines(v, full),
                _ => 1,
            };
            (
                th + self.s(6) + self.s(26) * n + self.s(6) * (n - 1) + self.s(9),
                top + th + self.s(6) + self.s(13),
                full,
            )
        } else {
            let rh = if desc.is_some() {
                pad * 2 + lh + dl * dh
            } else {
                self.s(34)
            };
            (rh, top + rh / 2, avail)
        };
        let ly = if desc.is_none() && !stacked {
            top + (rh - lh) / 2
        } else {
            top + pad
        };
        let lx = self.s(LX);
        self.txt(
            label,
            F13,
            if on { FG } else { PLACE },
            [lx, ly, tw, lh],
            false,
            false,
        );
        if let Some(d) = &desc {
            let col = if on { MUTED } else { PLACE };
            self.txt(d, F12, col, [lx, ly + lh, tw, dl * dh], false, true);
        }
        if tip.is_some() {
            self.push(Id::None, Kind::Zone, [lx, top, tw, rh], true, "");
            self.els.last_mut().unwrap().tip = tip;
        }
        let cx = if stacked { lx } else { self.s(RX) - cw };
        self.place(&ctl, cx, yc, on, full);
        self.y += rh;
    }

    fn group(&mut self, text: &str, gap: bool) {
        if gap {
            self.y += self.s(14);
        }
        let r = [self.s(LX), self.y, self.s(CW), self.s(16)];
        self.txt(&text.to_uppercase(), F11B, MUTED, r, false, false);
        self.y += self.s(22);
        self.first = true;
    }

    fn pill(&mut self, label: S, desc: Option<S>, tip: Option<S>, on: bool, p: Pl) {
        self.row(
            self.t(label),
            desc.map(|d| self.t(d).to_string()),
            tip,
            on,
            Ctl::Pill(p),
        );
    }

    fn num(&mut self, label: S, desc: Option<S>, on: bool, n: Num) {
        self.row(
            self.t(label),
            desc.map(|d| self.t(d).to_string()),
            None,
            on,
            Ctl::Num(n),
        );
    }

    // ----- разделы

    fn sec_screen(&mut self) {
        let d = self.i.d;
        let b = self.t(S::BtnNow);
        let w = self.btn_w(b, Style::Accent);
        let r = [self.s(RX) - w, self.s(16), w, self.s(26)];
        self.push(Id::Now, Kind::Btn(Style::Accent), r, true, b);
        self.num(S::DimAfter, Some(S::DescDim), true, Num::Dim);
        self.num(S::BlackAfter, Some(S::DescBlack), true, Num::Black);
        self.row(self.t(S::Dimming), None, None, true, Ctl::Slider(Sl::Level));
        self.num(S::Fade, Some(S::DescFade), true, Num::Fade);
        let on = screens_on(&d.cfg.blank_screens, self.i.screens);
        let partial = self.i.screens.len() > 1 && on.iter().any(|&b| !b);
        let desc = if partial {
            S::DescLockMulti
        } else {
            S::DescLock
        };
        self.pill(S::LockOn, Some(desc), Some(S::TipLock), true, Pl::Lock);
        let btns = self
            .i
            .screens
            .iter()
            .zip(on)
            .enumerate()
            .map(|(k, (sc, on))| {
                let name = if sc.primary {
                    format!("{} · {}", k + 1, self.t(S::ScrMain))
                } else {
                    format!("{} · {}×{}", k + 1, sc.w, sc.h)
                };
                (Id::Screen(k as u8), name, Style::Choice(on))
            })
            .collect();
        let desc = format!("{}{}", self.t(S::DescScreens), self.i.screens.len());
        self.row(self.t(S::Screens), Some(desc), None, true, Ctl::Btns(btns));
    }

    fn sec_battery(&mut self) {
        let d = self.i.d;
        self.group(self.t(S::GrpBattery), false);
        self.pill(S::BatOn, Some(S::DescBat), None, true, Pl::BatOn);
        let on = d.cfg.battery_times;
        self.num(S::DimAfter, None, on, Num::BatDim);
        self.num(S::BlackAfter, None, on, Num::BatBlack);
        self.group(self.t(S::GrpNight), true);
        self.pill(S::NightOn, Some(S::DescNight), None, true, Pl::NightOn);
        let on = d.cfg.night;
        self.row(self.t(S::NightSpan), None, None, on, Ctl::Span);
        self.num(S::DimAfter, None, on, Num::NightDim);
        self.num(S::BlackAfter, None, on, Num::NightBlack);
        self.row(
            self.t(S::NightDimming),
            None,
            None,
            on,
            Ctl::Slider(Sl::NightLevel),
        );
    }

    fn sec_mouse(&mut self) {
        let d = self.i.d;
        self.pill(
            S::Guard,
            Some(S::DescGuard),
            Some(S::TipGuard),
            true,
            Pl::Guard,
        );
        let on = d.cfg.mouse_guard;
        self.row(
            self.t(S::GuardPx),
            None,
            Some(S::TipGuardPx),
            on,
            Ctl::Num(Num::GuardPx),
        );
        self.pill(S::CornerOn, None, Some(S::TipCornerOn), true, Pl::CornerOn);
        let on = d.cfg.corner != Corner::None;
        let names = [S::CornerTl, S::CornerTr, S::CornerBl, S::CornerBr];
        let btns = names
            .iter()
            .enumerate()
            .map(|(k, n)| {
                (
                    Id::Corner(k as u8),
                    self.t(*n).to_string(),
                    Style::Choice(d.cfg.corner == Corner::ALL[k + 1]),
                )
            })
            .collect();
        self.row(
            self.t(S::CornerWhich),
            None,
            Some(S::TipCorner),
            on,
            Ctl::Btns(btns),
        );
        self.row(
            self.t(S::CornerHold),
            Some(self.t(S::DescHold).to_string()),
            Some(S::TipHold),
            on,
            Ctl::Num(Num::CornerHold),
        );
    }

    fn sec_keep(&mut self) {
        self.pill(S::Full, Some(S::DescFull), None, true, Pl::Full);
        self.pill(
            S::Video,
            Some(S::DescVideo),
            Some(S::TipVideo),
            true,
            Pl::Video,
        );
        self.pill(
            S::Sound,
            Some(S::DescSound),
            Some(S::TipSound),
            true,
            Pl::Sound,
        );
        let (lx, full, rh) = (self.s(LX), self.s(CW), self.s(LIST_ROW));
        self.group(self.t(S::GrpApps), true);
        let list = &self.i.d.cfg.exclude_processes;
        let bh = rh * ROWS_ADDED as i32 + self.s(4);
        self.list_box([lx, self.y, full, bh]);
        if list.is_empty() {
            let r = [lx + self.s(12), self.y, full - self.s(24), bh];
            self.txt(self.t(S::ListEmpty), F12, MUTED, r, false, false);
        } else {
            let off = self.i.scroll[0].min(list.len().saturating_sub(ROWS_ADDED));
            for (k, p) in list.iter().enumerate().skip(off).take(ROWS_ADDED) {
                let y = self.y + self.s(2) + (k - off) as i32 * rh;
                self.list_row(Id::ListDel(k as u16), p, S::RowDel, y, rh);
            }
            self.thumb(list.len(), off, ROWS_ADDED, bh);
        }
        self.y += bh;
        self.group(self.t(S::GrpRunning), true);
        let room = self.s(H_LOGIC) - self.s(BAR) - self.s(12) - self.y - self.s(4);
        let rows_run = ((room / rh).max(0) as usize).clamp(2, ROWS_RUN);
        let bh = rh * rows_run as i32 + self.s(4);
        self.list_box([lx, self.y, full, bh]);
        let run = self.i.running;
        if run.is_empty() {
            let r = [lx + self.s(12), self.y, full - self.s(24), bh];
            self.txt(self.t(S::RunNone), F12, MUTED, r, false, false);
        } else {
            let off = self.i.scroll[1].min(run.len().saturating_sub(rows_run));
            for (k, p) in run.iter().enumerate().skip(off).take(rows_run) {
                let y = self.y + self.s(2) + (k - off) as i32 * rh;
                self.list_row(Id::ListAdd(k as u16), p, S::RowAdd, y, rh);
            }
            self.thumb(run.len(), off, rows_run, bh);
        }
        self.y += bh;
    }

    fn list_box(&mut self, r: [i32; 4]) {
        self.push(Id::None, Kind::Box, r, true, "");
        self.els.last_mut().unwrap().tip = None;
    }

    fn list_row(&mut self, id: Id, name: &str, act: S, y: i32, rh: i32) {
        let (lx, full) = (self.s(LX), self.s(CW));
        let t = self.t(act);
        let bw = self.m(t, F13) + self.s(20);
        let sb = self.s(10);
        self.txt(
            name,
            F13,
            FG,
            [lx + self.s(12), y, full - bw - self.s(24) - sb, rh],
            false,
            false,
        );
        self.push(
            id,
            Kind::Btn(Style::Flat),
            [lx + full - bw - sb, y + self.s(1), bw, rh - self.s(2)],
            true,
            t,
        );
    }

    fn thumb(&mut self, n: usize, off: usize, vis: usize, bh: i32) {
        if n <= vis {
            return;
        }
        let (lx, full) = (self.s(LX), self.s(CW));
        let track = bh - self.s(8);
        let th = (track * vis as i32 / n as i32).max(self.s(10));
        let ty = self.y + self.s(4) + (track - th) * off as i32 / (n - vis) as i32;
        let w = self.s(3);
        self.push(
            Id::None,
            Kind::Thumb,
            [lx + full - w - self.s(4), ty, w, th],
            true,
            "",
        );
    }

    fn sec_panel(&mut self) {
        let d = self.i.d;
        self.pill(S::TbOn, Some(S::DescTb), None, true, Pl::TbOn);
        self.row(
            self.t(S::TbLevel),
            None,
            None,
            d.cfg.taskbar_dim,
            Ctl::Slider(Sl::TbLevel),
        );
        let names = [S::LookNormal, S::LookBlack, S::LookClear, S::LookBlur];
        for (label, win) in [(S::LookWin, true), (S::LookDesk, false)] {
            let cur = if win {
                d.cfg.taskbar_look_windows
            } else {
                d.cfg.taskbar_look_desktop
            };
            let btns = names
                .iter()
                .enumerate()
                .map(|(k, n)| {
                    let id = if win {
                        Id::LookWin(k as u8)
                    } else {
                        Id::LookDesk(k as u8)
                    };
                    (
                        id,
                        self.t(*n).to_string(),
                        Style::Choice(cur == TbLook::ALL[k]),
                    )
                })
                .collect();
            self.row(self.t(label), None, None, true, Ctl::Btns(btns));
        }
        self.pill(S::HidePeek, Some(S::DescPeek), None, true, Pl::Peek);
        self.pill(S::HideIcons, Some(S::DescIcons), None, true, Pl::Icons);
    }

    fn sec_dot(&mut self) {
        let st = match self.i.d.cfg.reddot_last {
            Some(DotState::Off) => S::RdIsOff,
            Some(DotState::On) => S::RdIsOn,
            Some(DotState::Blink) => S::RdIsBlink,
            None => S::RdIsUnknown,
        };
        self.row(
            self.t(S::RdNow),
            Some(self.t(S::DescRdNow).to_string()),
            None,
            true,
            Ctl::Value(self.t(st).to_string()),
        );
        let on = !self.i.rd_busy;
        let btns = [S::RdOff, S::RdOn, S::RdBlink]
            .iter()
            .enumerate()
            .map(|(k, n)| (Id::Led(k as u8), self.t(*n).to_string(), Style::Shield))
            .collect();
        self.row(
            self.t(S::RdSwitch),
            Some(self.t(S::DescRdSwitch).to_string()),
            None,
            true,
            Ctl::Btns(btns),
        );
        self.pill(S::RdStart, None, None, on, Pl::RdStart);
        self.pill(S::RdWake, None, None, on, Pl::RdWake);
    }

    fn sec_app(&mut self) {
        let d = self.i.d;
        self.pill(S::Autostart, None, None, true, Pl::Auto);
        self.pill(S::TrayIcon, Some(S::DescTray), None, true, Pl::Tray);
        self.pill(S::Pause, Some(S::DescPause), None, true, Pl::Pause);
        let lang = lang_of(&d.cfg);
        let btns = LANGS
            .iter()
            .enumerate()
            .map(|(k, (t, _, l))| (Id::Lang(k as u8), t.to_string(), Style::Choice(*l == lang)))
            .collect();
        self.row(self.t(S::LangLbl), None, None, true, Ctl::Btns(btns));
        self.row(
            self.t(S::HotkeyLbl),
            Some(self.t(S::DescHotkey).to_string()),
            None,
            true,
            Ctl::Hotkey,
        );
        self.group(self.t(S::GrpAbout), true);
        self.row(
            concat!("OledOff ", env!("CARGO_PKG_VERSION")),
            Some(self.t(S::DescAbout).to_string()),
            None,
            true,
            Ctl::Link,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Строки интерфейса вне таблицы i18n тоже без тире (длинного и короткого).
    #[test]
    fn literals_without_dash() {
        let mut all = vec![LINK, concat!("OledOff ", env!("CARGO_PKG_VERSION"))];
        all.extend(LANGS.iter().map(|l| l.0));
        for s in all {
            assert!(!s.contains(['\u{2014}', '\u{2013}']), "тире: {s}");
        }
    }
}
