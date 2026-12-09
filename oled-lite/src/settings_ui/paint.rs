//! Своя отрисовка окна настроек: GDI в память, потом один BitBlt. Скругления и значки рисуются
//! в двойном размере и сжимаются (HALFTONE), чтобы края были гладкими.

use super::view::*;
use super::*;

pub const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

pub const BG: u32 = rgb(0x15, 0x16, 0x1a);
pub const RAILBG: u32 = rgb(0x17, 0x18, 0x1c);
pub const HEADZ: u32 = rgb(0x1c, 0x1d, 0x22);
pub const LINE: u32 = rgb(0x2a, 0x2c, 0x33);
pub const SOFT: u32 = rgb(0x23, 0x25, 0x2b);
pub const FG: u32 = rgb(0xe8, 0xe9, 0xec);
pub const SEC: u32 = rgb(0xa4, 0xa7, 0xb0);
pub const MUTED: u32 = rgb(0x8b, 0x8f, 0x9a);
pub const PLACE: u32 = rgb(0x6d, 0x71, 0x7c);
pub const ACCENT: u32 = rgb(0xf6, 0x62, 0x3d);
pub const HOVER: u32 = rgb(0x23, 0x25, 0x2c);

/// Что подсвечивать при отрисовке.
pub struct Vis {
    pub hover: Id,
    pub press: Id,
    pub focus: Id,
    pub kbd: bool,
    /// Текст поля выделен целиком (первый ввод заменит его).
    pub sel: bool,
}

pub struct Canvas {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    fonts: [HFONT; 5],
    shield: HICON,
    dpi: u32,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
            for f in self.fonts {
                DeleteObject(f);
            }
            if !self.shield.is_null() {
                DestroyIcon(self.shield);
            }
        }
    }
}

/// Гарнитура окна: для китайского родная, иначе Windows подставляет иероглифы из разных шрифтов.
pub fn face(lang: Lang) -> &'static str {
    if lang == Lang::Zh {
        "Microsoft YaHei UI"
    } else {
        "Segoe UI"
    }
}

fn blend(a: u32, b: u32, t: u32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 0xff, (b >> s) & 0xff);
        ((x * t + y * (100 - t)) / 100) << s
    };
    ch(0) | ch(8) | ch(16)
}

/// Щит UAC: при масштабе выше 125 % берём большой (32 px) и ужимаем, а не растягиваем 16 px.
/// Значок извлекаем из файла сами: `SHGSI_ICON` поднимает системный список значков оболочки,
/// и тот остаётся в процессе навсегда (+2 МБ private, +36 объектов GDI после закрытия окна).
fn shield_icon(dpi: u32) -> HICON {
    unsafe {
        let mut si: SHSTOCKICONINFO = zeroed();
        si.cbSize = size_of::<SHSTOCKICONINFO>() as u32;
        if SHGetStockIconInfo(SIID_SHIELD, SHGSI_ICONLOCATION, &mut si) != 0 {
            return null_mut();
        }
        // те же размеры, что у списка значков оболочки
        let size = GetSystemMetrics(if dpi > 120 { SM_CXICON } else { SM_CXSMICON }) as u32;
        let mut ic: HICON = null_mut();
        SHDefExtractIconW(
            si.szPath.as_ptr(),
            si.iIcon,
            0,
            &mut ic,
            null_mut(),
            size | (size << 16),
        );
        ic
    }
}

impl Canvas {
    pub fn new(w: i32, h: i32, dpi: u32, lang: Lang) -> Canvas {
        unsafe {
            let sdc = GetDC(null_mut());
            let dc = CreateCompatibleDC(sdc);
            let bmp = CreateCompatibleBitmap(sdc, w, h);
            ReleaseDC(null_mut(), sdc);
            let old = SelectObject(dc, bmp);
            let mk = |px: i32, bold: bool| {
                CreateFontW(
                    -((px * dpi as i32 + 48) / 96),
                    0,
                    0,
                    0,
                    if bold { 700 } else { 400 },
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    super::w(face(lang)).as_ptr(),
                )
            };
            let fonts = [
                mk(13, false),
                mk(12, false),
                mk(18, true),
                mk(11, true),
                mk(13, true),
            ];
            SetBkMode(dc, TRANSPARENT as i32);
            SelectObject(dc, fonts[0]);
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SelectObject(dc, GetStockObject(DC_PEN));
            Canvas {
                dc,
                bmp,
                old,
                fonts,
                shield: shield_icon(dpi),
                dpi,
            }
        }
    }

    fn s(&self, v: i32) -> i32 {
        sc(v, self.dpi)
    }

    pub fn text_w(&self, t: &str, f: u8) -> i32 {
        unsafe {
            SelectObject(self.dc, self.fonts[f as usize]);
            let ws = super::w(t);
            let mut sz: SIZE = zeroed();
            GetTextExtentPoint32W(self.dc, ws.as_ptr(), ws.len() as i32 - 1, &mut sz);
            sz.cx
        }
    }

    /// Высота одной строки шрифта.
    pub fn line_h(&self, f: u8) -> i32 {
        unsafe {
            SelectObject(self.dc, self.fonts[f as usize]);
            let one = [b'A' as u16, b'g' as u16];
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 1,
                bottom: 0,
            };
            DrawTextW(
                self.dc,
                one.as_ptr(),
                2,
                &mut r,
                DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX,
            );
            r.bottom.max(1)
        }
    }

    /// Число строк текста при переносе по словам в ширине `width`.
    pub fn lines(&self, t: &str, f: u8, width: i32) -> i32 {
        unsafe {
            SelectObject(self.dc, self.fonts[f as usize]);
            let ws = super::w(t);
            let calc = |text: *const u16, n: i32, flags: u32| {
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: width.max(1),
                    bottom: 0,
                };
                DrawTextW(self.dc, text, n, &mut r, flags | DT_CALCRECT | DT_NOPREFIX);
                r.bottom
            };
            let one = super::w("Ag");
            let lh = calc(one.as_ptr(), 2, DT_SINGLELINE).max(1);
            let h = calc(ws.as_ptr(), -1, DT_WORDBREAK);
            ((h + lh / 2) / lh).max(1)
        }
    }

    fn fill(&self, r: [i32; 4], c: u32) {
        unsafe {
            SetDCBrushColor(self.dc, c);
            let rc = RECT {
                left: r[0],
                top: r[1],
                right: r[0] + r[2],
                bottom: r[1] + r[3],
            };
            FillRect(self.dc, &rc, GetStockObject(DC_BRUSH) as HBRUSH);
        }
    }

    fn frame(&self, r: [i32; 4], c: u32) {
        unsafe {
            SetDCBrushColor(self.dc, c);
            let rc = RECT {
                left: r[0],
                top: r[1],
                right: r[0] + r[2],
                bottom: r[1] + r[3],
            };
            FrameRect(self.dc, &rc, GetStockObject(DC_BRUSH) as HBRUSH);
        }
    }

    fn text(&self, t: &str, r: [i32; 4], f: u8, c: u32, flags: u32) {
        unsafe {
            SelectObject(self.dc, self.fonts[f as usize]);
            SetTextColor(self.dc, c);
            let mut rc = RECT {
                left: r[0],
                top: r[1],
                right: r[0] + r[2],
                bottom: r[1] + r[3],
            };
            DrawTextW(
                self.dc,
                super::w(t).as_ptr(),
                -1,
                &mut rc,
                flags | DT_NOPREFIX,
            );
        }
    }

    /// Рисует фигуры в двойном размере на копии фона и сжимает обратно в `r`.
    fn ss(&self, r: [i32; 4], bg: u32, f: impl FnOnce(HDC)) {
        unsafe {
            let [x, y, w, h] = r;
            if w <= 0 || h <= 0 {
                return;
            }
            let dc2 = CreateCompatibleDC(self.dc);
            let b2 = CreateCompatibleBitmap(self.dc, w * 2, h * 2);
            let o = SelectObject(dc2, b2);
            SelectObject(dc2, GetStockObject(DC_BRUSH));
            SelectObject(dc2, GetStockObject(DC_PEN));
            shape_rect(dc2, 0, 0, w * 2, h * 2, 0, bg);
            f(dc2);
            SetStretchBltMode(self.dc, HALFTONE);
            SetBrushOrgEx(self.dc, 0, 0, null_mut());
            StretchBlt(self.dc, x, y, w, h, dc2, 0, 0, w * 2, h * 2, SRCCOPY);
            SelectObject(dc2, o);
            DeleteObject(b2);
            DeleteDC(dc2);
        }
    }

    // ----- отрисовка

    pub fn draw(&self, els: &[El], v: &Vis, w: i32, h: i32) {
        let rail = self.s(RAIL_W);
        let (band, bar) = (self.s(BAND), self.s(BAR));
        self.fill([0, 0, w, h], BG);
        self.fill([0, 0, rail, h], RAILBG);
        self.fill([rail - 1, 0, 1, h], SOFT);
        self.fill([rail, 0, w - rail, band], HEADZ);
        self.fill([rail, band - 1, w - rail, 1], LINE);
        self.fill([rail, h - bar, w - rail, bar], HEADZ);
        self.fill([rail, h - bar, w - rail, 1], LINE);
        for e in els {
            self.el(e, v);
        }
    }

    fn el(&self, e: &El, v: &Vis) {
        let hover = v.hover == e.id && e.id != Id::None && e.on;
        let press = v.press == e.id && hover;
        let focus = v.kbd && v.focus == e.id && e.id != Id::None;
        let r = e.r;
        match e.kind {
            Kind::Zone => {}
            Kind::Line(c) => self.fill(r, c),
            Kind::Text {
                font,
                color,
                right,
                wrap,
            } => {
                let flags = if wrap {
                    DT_WORDBREAK | DT_END_ELLIPSIS | DT_LEFT
                } else {
                    DT_VCENTER
                        | DT_SINGLELINE
                        | DT_END_ELLIPSIS
                        | if right { DT_RIGHT } else { DT_LEFT }
                };
                self.text(&e.text, r, font, color, flags);
            }
            Kind::Rail { icon, active } => {
                if hover {
                    // вертикальная линия справа остаётся
                    self.fill([r[0], r[1], r[2] - 1, r[3]], HOVER);
                }
                let c = if active {
                    ACCENT
                } else if hover {
                    FG
                } else {
                    SEC
                };
                let isz = self.s(16);
                let ix = self.s(14);
                self.icon(
                    icon,
                    [ix, r[1] + (r[3] - isz) / 2, isz, isz],
                    c,
                    if hover { HOVER } else { RAILBG },
                );
                let tx = ix + isz + self.s(10);
                let f = if active { F13B } else { F13 };
                self.text(
                    &e.text,
                    [tx, r[1], r[2] - tx - self.s(6), r[3]],
                    f,
                    c,
                    DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                if focus {
                    self.frame(
                        [r[0] + self.s(2), r[1] + 1, r[2] - self.s(4), r[3] - 2],
                        MUTED,
                    );
                }
            }
            Kind::Box => self.ss(r, BG, |dc| {
                let k = self.s(6) * 2;
                ring(dc, r[2] * 2, r[3] * 2, k, 2, SOFT, RAILBG);
            }),
            Kind::Thumb => self.ss(r, RAILBG, |dc| {
                shape_rect(dc, 0, 0, r[2] * 2, r[3] * 2, r[2], LINE)
            }),
            Kind::Pill(on) => self.pill(r, on, e.on, focus),
            Kind::Slider { lo, hi, val } => self.slider(r, (lo, hi, val), e.on, focus),
            Kind::Btn(st) => self.button(e, st, hover, press, focus, v),
            Kind::Field { active } => {
                let fill = if hover && !active { HOVER } else { BG };
                let border = if active || focus {
                    MUTED
                } else if e.on {
                    LINE
                } else {
                    SOFT
                };
                self.ss(r, BG, |dc| {
                    ring(dc, r[2] * 2, r[3] * 2, self.s(4) * 2, 2, border, fill);
                });
                let col = if !e.on {
                    PLACE
                } else if active && e.id == Id::Hotkey {
                    MUTED
                } else {
                    FG
                };
                if active && v.sel && e.id != Id::Hotkey {
                    let tw = self.text_w(&e.text, F13);
                    let sx = r[0] + (r[2] - tw) / 2;
                    self.fill([sx - 2, r[1] + self.s(4), tw + 4, r[3] - self.s(8)], LINE);
                }
                self.text(
                    &e.text,
                    r,
                    F13,
                    col,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                if active && !v.sel && e.id != Id::Hotkey {
                    let tw = self.text_w(&e.text, F13);
                    let cx = r[0] + (r[2] + tw) / 2 + 1;
                    self.fill([cx, r[1] + self.s(5), 1, r[3] - self.s(10)], FG);
                }
            }
            Kind::Link => {
                self.text(
                    &e.text,
                    r,
                    F13,
                    ACCENT,
                    DT_VCENTER | DT_SINGLELINE | DT_LEFT,
                );
                if focus || hover {
                    self.fill([r[0], r[1] + r[3] - self.s(2), r[2] - 2, 1], ACCENT);
                }
            }
        }
    }

    fn pill(&self, r: [i32; 4], on: bool, enabled: bool, focus: bool) {
        if focus {
            self.ring_around(r, self.s(10));
        }
        let (accent, off) = if enabled {
            (ACCENT, MUTED)
        } else {
            (blend(ACCENT, BG, 40), blend(MUTED, BG, 45))
        };
        self.ss(r, BG, |dc| {
            let (w, h) = (r[2] * 2, r[3] * 2);
            let kd = h * 12 / 20;
            let mg = (h - kd) / 2;
            if on {
                shape_rect(dc, 0, 0, w, h, h / 2, accent);
                circle(dc, w - mg - kd / 2, h / 2, kd / 2, BG);
            } else {
                let bw = (3 * self.dpi as i32 / 96).max(2);
                ring(dc, w, h, h / 2, bw, off, BG);
                circle(dc, mg + kd / 2 + bw / 2, h / 2, kd / 2, off);
            }
        });
    }

    fn slider(&self, r: [i32; 4], (lo, hi, val): (i32, i32, i32), enabled: bool, focus: bool) {
        if focus {
            self.ring_around(r, self.s(8));
        }
        let (accent, knob) = if enabled {
            (ACCENT, FG)
        } else {
            (blend(ACCENT, BG, 40), blend(FG, BG, 45))
        };
        self.ss(r, BG, |dc| {
            let (w, h) = (r[2] * 2, r[3] * 2);
            let hr = self.s(7) * 2;
            let th = self.s(4) * 2;
            let ty = (h - th) / 2;
            let tw = w - hr * 2;
            let t = (val.clamp(lo, hi) - lo) as i64 * tw as i64 / (hi - lo).max(1) as i64;
            let hx = hr + t as i32;
            shape_rect(dc, hr, ty, tw, th, th / 2, LINE);
            shape_rect(dc, hr, ty, t as i32, th, th / 2, accent);
            circle(dc, hx, h / 2, hr, knob);
        });
    }

    /// Кольцо фокуса вокруг круглого элемента (фон окна, внутри кольца ничего не закрывается).
    fn ring_around(&self, r: [i32; 4], rad: i32) {
        let g = self.s(3);
        let rr_ = [r[0] - g, r[1] - g, r[2] + g * 2, r[3] + g * 2];
        self.ss(rr_, BG, |dc| {
            ring(dc, rr_[2] * 2, rr_[3] * 2, rad * 2, 2, MUTED, BG)
        });
    }

    fn button(&self, e: &El, st: Style, hover: bool, press: bool, focus: bool, _v: &Vis) {
        let r = e.r;
        let flat = st == Style::Flat;
        // подложка и внутренность - цвет полосы, на которой стоит кнопка
        let in_band = r[1] < self.s(BAND) || r[1] >= self.s(H_LOGIC) - self.s(BAR);
        let mut fill = if in_band { HEADZ } else { BG };
        let under = if flat {
            RAILBG
        } else if in_band {
            HEADZ
        } else {
            BG
        };
        if hover || press {
            fill = HOVER;
        } else if flat {
            fill = RAILBG;
        }
        let sel = st == Style::Choice(true);
        let mut col = match st {
            Style::Accent => ACCENT,
            _ if sel => ACCENT,
            _ if hover => FG,
            _ => SEC,
        };
        if !e.on {
            col = PLACE;
        }
        let border = if focus {
            MUTED
        } else if !e.on {
            SOFT
        } else {
            LINE
        };
        self.ss(r, under, |dc| {
            let k = self.s(if flat { 4 } else { 6 }) * 2;
            if flat && focus {
                ring(dc, r[2] * 2, r[3] * 2, k / 2, 2, border, fill);
            } else if flat {
                shape_rect(dc, 0, 0, r[2] * 2, r[3] * 2, k / 2, fill);
            } else {
                ring(dc, r[2] * 2, r[3] * 2, k, 2, border, fill);
            }
        });
        let flags = DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
        let tw = self.text_w(&e.text, F13);
        match st {
            Style::Choice(true) => {
                let ck = self.s(10);
                let total = ck + self.s(6) + tw;
                let x0 = r[0] + (r[2] - total) / 2;
                self.check([x0, r[1] + (r[3] - ck) / 2, ck, ck], col, fill);
                self.text(
                    &e.text,
                    [x0 + ck + self.s(6), r[1], tw + 4, r[3]],
                    F13,
                    col,
                    flags,
                );
            }
            Style::Shield => {
                let ic = self.s(16);
                let total = ic + self.s(6) + tw;
                let x0 = r[0] + (r[2] - total) / 2;
                if !self.shield.is_null() {
                    unsafe {
                        DrawIconEx(
                            self.dc,
                            x0,
                            r[1] + (r[3] - ic) / 2,
                            self.shield,
                            ic,
                            ic,
                            0,
                            null_mut(),
                            DI_NORMAL,
                        );
                    }
                }
                self.text(
                    &e.text,
                    [x0 + ic + self.s(6), r[1], tw + 4, r[3]],
                    F13,
                    col,
                    flags,
                );
            }
            _ => self.text(&e.text, r, F13, col, flags | DT_CENTER),
        }
    }

    fn check(&self, r: [i32; 4], c: u32, bg: u32) {
        self.ss(r, bg, |dc| {
            let (w, h) = (r[2] * 2, r[3] * 2);
            let pts = [
                (w / 10, h * 11 / 20),
                (w * 4 / 10, h * 17 / 20),
                (w * 9 / 10, h * 2 / 10),
            ];
            line(dc, &pts, (3 * self.dpi as i32 / 96).max(3), c);
        });
    }

    /// Значки разделов: рисуются примитивами на сетке 32 x 32.
    fn icon(&self, kind: u8, r: [i32; 4], c: u32, bg: u32) {
        self.ss(r, bg, |dc| {
            let k = r[2]; // сторона значка; в двойном размере сетка 32 = 2k, единица = k/16
            let p = |v: i32| v * k / 16;
            let bw = p(3).max(2);
            match kind {
                0 => {
                    circle(dc, p(14), p(16), p(11), c);
                    circle(dc, p(21), p(12), p(10), bg);
                }
                1 => {
                    ring_at(dc, p(2), p(8), p(24), p(16), p(3), bw, c, bg);
                    shape_rect(dc, p(27), p(12), p(3), p(8), p(1), c);
                    shape_rect(dc, p(6), p(12), p(8), p(8), p(1), c);
                }
                2 => {
                    ring_at(dc, p(9), p(2), p(14), p(28), p(7), bw, c, bg);
                    shape_rect(dc, p(9), p(12), p(14), bw, 0, c);
                    shape_rect(dc, p(15), p(6), p(2), p(4), p(1), c);
                }
                3 => {
                    shape_rect(dc, p(8), p(6), p(5), p(20), p(1), c);
                    shape_rect(dc, p(19), p(6), p(5), p(20), p(1), c);
                }
                4 => {
                    ring_at(dc, p(2), p(5), p(28), p(22), p(3), bw, c, bg);
                    shape_rect(dc, p(2), p(21), p(28), p(6), p(2), c);
                }
                5 => {
                    circle(dc, p(16), p(16), p(13), c);
                    circle(dc, p(16), p(16), p(10), bg);
                    circle(dc, p(16), p(16), p(6), c);
                }
                _ => {
                    let (cx, cy) = (p(16) as f32, p(16) as f32);
                    let mut pts: Vec<POINT> = Vec::with_capacity(32);
                    for i in 0..8 {
                        let a = i as f32 * std::f32::consts::FRAC_PI_4;
                        for (da, rad) in
                            [(-0.42f32, 11.0f32), (-0.2, 14.5), (0.2, 14.5), (0.42, 11.0)]
                        {
                            let (s, co) = (a + da).sin_cos();
                            let rr_ = rad * k as f32 / 16.0;
                            pts.push(POINT {
                                x: (cx + co * rr_) as i32,
                                y: (cy + s * rr_) as i32,
                            });
                        }
                    }
                    unsafe {
                        SetDCBrushColor(dc, c);
                        SetDCPenColor(dc, c);
                        Polygon(dc, pts.as_ptr(), pts.len() as i32);
                    }
                    circle(dc, p(16), p(16), p(5), bg);
                }
            }
        });
    }
}

// ----- примитивы на DC двойного размера

fn shape_rect(dc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
    unsafe {
        SetDCBrushColor(dc, c);
        SetDCPenColor(dc, c);
        let r = r.min(w / 2).min(h / 2);
        if r <= 0 {
            Rectangle(dc, x, y, x + w, y + h);
        } else {
            RoundRect(dc, x, y, x + w, y + h, r * 2, r * 2);
        }
    }
}

fn circle(dc: HDC, cx: i32, cy: i32, rad: i32, c: u32) {
    unsafe {
        SetDCBrushColor(dc, c);
        SetDCPenColor(dc, c);
        Ellipse(dc, cx - rad, cy - rad, cx + rad, cy + rad);
    }
}

/// Рамка толщиной `bw` радиуса `r` на всю область (0, 0, w, h): внешний контур цветом `border`, внутри `fill`.
fn ring(dc: HDC, w: i32, h: i32, r: i32, bw: i32, border: u32, fill: u32) {
    ring_at(dc, 0, 0, w, h, r, bw, border, fill);
}

#[allow(clippy::too_many_arguments)]
fn ring_at(dc: HDC, x: i32, y: i32, w: i32, h: i32, r: i32, bw: i32, border: u32, fill: u32) {
    shape_rect(dc, x, y, w, h, r, border);
    shape_rect(
        dc,
        x + bw,
        y + bw,
        w - bw * 2,
        h - bw * 2,
        (r - bw).max(0),
        fill,
    );
}

fn line(dc: HDC, pts: &[(i32, i32)], width: i32, c: u32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, width, c);
        let old = SelectObject(dc, pen);
        MoveToEx(dc, pts[0].0, pts[0].1, null_mut());
        for p in &pts[1..] {
            LineTo(dc, p.0, p.1);
        }
        SelectObject(dc, old);
        DeleteObject(pen);
    }
}
