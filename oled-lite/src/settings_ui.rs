//! Окно настроек: одно окно, своя отрисовка GDI, разделы слева. Правки черновика применяются сразу.

mod paint;
mod view;

use super::*;
use paint::{Canvas, Vis, FG, HOVER, LINE};
use std::sync::atomic::AtomicIsize;
use view::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};

const T_SAVE: usize = 1;
const T_TASK: usize = 2;
const T_TIP: usize = 3;
const T_RESET: usize = 4;
/// Закончить правку поля или запись сочетания (потеря фокуса приходит синхронно, State мог быть занят).
const WM_END_INPUT: u32 = WM_APP + 10;
const ERROR_CANCELLED_CODE: u32 = ERROR_CANCELLED;

static DPI_OVERRIDE: AtomicU32 = AtomicU32::new(0);
/// Отладка: раздел, с которого открывается окно (255 - как обычно).
static SECTION_OVERRIDE: AtomicU32 = AtomicU32::new(255);
static SAVE_PENDING: AtomicBool = AtomicBool::new(false);
static SETTINGS_HWND: AtomicIsize = AtomicIsize::new(0);
/// Идёт запись сочетания: глобальная клавиша снята, чтобы окно могло принять и её.
static HK_FOCUS: AtomicBool = AtomicBool::new(false);
/// Сочетание с Alt только что записано: его хвост (WM_SYSCHAR, отпускание) окно не передаёт Windows.
static EAT_SYS: AtomicBool = AtomicBool::new(false);
static TIP_CLASS: AtomicBool = AtomicBool::new(false);

/// Отладочный аргумент `--dpi=N`: принудительный масштаб для проверки вёрстки.
pub fn set_dpi_override(dpi: u32) {
    DPI_OVERRIDE.store(dpi, Ordering::Relaxed);
}

/// Отладочный аргумент `--section=N`: открыть окно на разделе N (0..6).
pub fn set_section_override(n: u32) {
    SECTION_OVERRIDE.store(n, Ordering::Relaxed);
}

#[derive(Clone, PartialEq)]
struct Draft {
    cfg: Settings,
    autostart: bool,
    paused: bool,
}

struct Edit {
    n: Num,
    buf: String,
    /// Текст выделен целиком: первая цифра заменит его.
    sel: bool,
}

struct Ui {
    dpi: u32,
    cv: Canvas,
    els: Vec<El>,
    dirty: bool,
    draft: Draft,
    /// Последнее применённое состояние: любое отличие draft от него применяется сразу.
    prev: Draft,
    sec: u8,
    screens: Vec<ScreenInfo>,
    running: Vec<String>,
    scroll: [usize; 2],
    /// Накопленная дельта колеса по двум спискам (120 = строка).
    wheel: [i32; 2],
    hover: Id,
    press: Id,
    focus: Id,
    kbd: bool,
    track: bool,
    drag: Option<Sl>,
    edit: Option<Edit>,
    capture: bool,
    reset_ask: bool,
    last_corner: Corner,
    monitor_note: String,
    note: String,
    msg: Option<(S, bool)>,
    /// `reddot\LedDot.exe`, если он лежит рядом с exe: без него раздела красной точки нет.
    reddot: Option<PathBuf>,
    /// Последнее прочитанное состояние задачи Планировщика.
    rd: reddot::TaskState,
    /// Изменение задачи, ожидающее завершения процесса с повышением.
    pending: Option<reddot::Pending>,
    tip_for: Option<S>,
    tip_win: HWND,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

fn ui_with<R>(f: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    UI.with(|u| u.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f)))
}

fn sc(v: i32, dpi: u32) -> i32 {
    (v * dpi as i32 + 48) / 96
}

fn client_px(dpi: u32) -> (i32, i32) {
    (sc(W_LOGIC, dpi), sc(H_LOGIC, dpi))
}

fn same_tip(a: Option<S>, b: Option<S>) -> bool {
    a.map(|s| s as usize) == b.map(|s| s as usize)
}

/// Запущенные программы, ещё не внесённые в список.
fn candidates(running: &[String], excluded: &[String]) -> Vec<String> {
    running
        .iter()
        .filter(|p| !excluded.contains(p))
        .cloned()
        .collect()
}

fn relayout(u: &mut Ui) {
    let lang = lang_of(&u.draft.cfg);
    let c = &u.draft.cfg;
    u.note = match u.msg {
        Some((m, _)) => tr(lang, m).to_string(),
        None => {
            let tail = if c.black_after_s < c.dim_after_s {
                tr(lang, S::EarlyBlack)
            } else {
                u.monitor_note.as_str()
            };
            let sep = if lang == Lang::Zh { "。" } else { ". " };
            format!("{}{sep}{tail}", tr(lang, S::BaseHint))
        }
    };
    let cands = candidates(&u.running, &c.exclude_processes);
    let cv = &u.cv;
    let m = |t: &str, f: u8| cv.text_w(t, f);
    let lines = |t: &str, f: u8, w: i32| cv.lines(t, f, w);
    let line_h = |f: u8| cv.line_h(f);
    let shown = match &u.pending {
        Some(p) => p.want,
        None => u.rd,
    };
    let inp = In {
        d: &u.draft,
        lang,
        sec: u.sec,
        led: u.reddot.is_some(),
        screens: &u.screens,
        running: &cands,
        scroll: u.scroll,
        rd: shown,
        rd_busy: u.pending.is_some(),
        reset_ask: u.reset_ask,
        note: &u.note,
        note_red: matches!(u.msg, Some((_, true))),
        edit: u.edit.as_ref().map(|e| (e.n, e.buf.as_str())),
        capture: u.capture,
        dpi: u.dpi,
        m: &m,
        lines: &lines,
        line_h: &line_h,
    };
    let els = build(&inp);
    u.els = els;
    u.dirty = true;
}

fn refresh(hwnd: HWND) {
    ui_with(relayout);
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

fn hit(els: &[El], x: i32, y: i32) -> Id {
    els.iter()
        .rev()
        .find(|e| e.id != Id::None && e.on && inside(e.r, x, y))
        .map_or(Id::None, |e| e.id)
}

fn inside(r: [i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

fn focusable(e: &El) -> bool {
    e.id != Id::None
        && e.on
        && matches!(
            e.kind,
            Kind::Pill(_) | Kind::Slider { .. } | Kind::Field { .. } | Kind::Btn(_) | Kind::Link
        )
}

// ---------- системные данные ----------

unsafe extern "system" fn enum_cb(h: HWND, lp: LPARAM) -> windows_sys::core::BOOL {
    let list = &mut *(lp as *mut Vec<String>);
    if IsWindowVisible(h) == 0 || !GetWindow(h, GW_OWNER).is_null() || GetWindowTextLengthW(h) == 0
    {
        return 1;
    }
    if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
        return 1;
    }
    let mut cloaked: i32 = 0;
    // DWMWA_CLOAKED = 14: окна UWP-оболочки, скрытые на другом рабочем столе
    if DwmGetWindowAttribute(h, 14, &mut cloaked as *mut i32 as *mut _, 4) == 0 && cloaked != 0 {
        return 1;
    }
    if let Some(exe) = window_exe(h) {
        list.push(exe.to_lowercase());
    }
    1
}

/// Запущенные программы с окнами, кроме самой OledOff.
fn running_programs(own: HWND) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    unsafe { EnumWindows(Some(enum_cb), &mut list as *mut Vec<String> as LPARAM) };
    let own_exe = window_exe(own).map(|e| e.to_lowercase());
    list.retain(|p| Some(p) != own_exe.as_ref());
    sort_small(&mut list, |a, b| a < b);
    list.dedup();
    list
}

/// Таймер выключения монитора по схеме питания Windows (если читается).
fn monitor_timeout_text(lang: Lang) -> String {
    let own = tr(lang, S::MonOwnTimer);
    unsafe {
        let mut scheme: *mut windows_sys::core::GUID = null_mut();
        if PowerGetActiveScheme(null_mut(), &mut scheme) != 0 || scheme.is_null() {
            return own.to_string();
        }
        let sub = windows_sys::core::GUID {
            data1: 0x7516b95f,
            data2: 0xf776,
            data3: 0x4464,
            data4: [0x8c, 0x53, 0x06, 0x16, 0x7f, 0x40, 0xcc, 0x99],
        };
        let setting = windows_sys::core::GUID {
            data1: 0x3c0bc021,
            data2: 0xc8a8,
            data3: 0x4e07,
            data4: [0xa9, 0x73, 0x6b, 0x14, 0xcb, 0xcb, 0x2b, 0x7e],
        };
        let mut ps: SYSTEM_POWER_STATUS = zeroed();
        let on_battery = GetSystemPowerStatus(&mut ps) != 0 && ps.ACLineStatus == 0;
        let mut secs = 0u32;
        let r = if on_battery {
            PowerReadDCValueIndex(null_mut(), scheme, &sub, &setting, &mut secs)
        } else {
            PowerReadACValueIndex(null_mut(), scheme, &sub, &setting, &mut secs)
        };
        LocalFree(scheme as *mut _);
        if r != 0 {
            return own.to_string();
        }
        match secs {
            0 => tr(lang, S::MonNever).to_string(),
            s if s % 60 == 0 => format!(
                "{}{} {}",
                tr(lang, S::MonOffIn),
                s / 60,
                tr(lang, S::UnitMin)
            ),
            s => format!("{}{s} {}", tr(lang, S::MonOffIn), tr(lang, S::UnitSec)),
        }
    }
}

// ---------- применение ----------

/// Применяет на лету только изменённое; возвращает горячую клавишу, которая реально зарегистрирована.
fn apply_draft(d: &Draft, prev: &Draft) -> Option<Hotkey> {
    let shots = SHOTS.load(Ordering::Relaxed);
    let accepted = with(|st| {
        if d.cfg.hotkey != st.cfg.hotkey && !shots {
            let old = st.cfg.hotkey;
            st.cfg.hotkey = d.cfg.hotkey;
            if !register_hotkey(st) {
                st.cfg.hotkey = old;
                register_hotkey(st);
            }
        }
        let hotkey = st.cfg.hotkey;
        st.cfg = Settings {
            hotkey,
            ..d.cfg.clone()
        };
        if d.paused != prev.paused && st.paused != d.paused {
            if shots {
                // toggle_pause трогает панель, угол и блокировку: в снимках только флаг
                st.paused = d.paused;
            } else {
                toggle_pause(st);
            }
        }
        if !shots {
            tray_sync(st);
            if d.cfg.lang != prev.cfg.lang && st.tray_added {
                tray(st, NIM_MODIFY);
            }
            taskbar::sync(st);
        }
        hotkey
    });
    // звук выключили: COM и ole32 освободить сразу, не ждать T_IDLE
    if prev.cfg.sound_keeps_on && !d.cfg.sound_keeps_on && !shots {
        crate::audio::release_all();
    }
    if d.autostart != prev.autostart && !shots && autostart_enabled() != d.autostart {
        set_autostart(d.autostart);
    }
    accepted
}

/// Правка черновика и немедленное применение.
fn change(hwnd: HWND, f: impl FnOnce(&mut Draft)) {
    ui_with(|u| f(&mut u.draft));
    flush(hwnd);
    refresh(hwnd);
}

/// Применить накопленное изменение, при смене уровня затемнения показать его на экране,
/// сохранение ini отложить на 400 мс после последнего изменения.
fn flush(hwnd: HWND) {
    let Some(Some((d, prev))) =
        ui_with(|u| (u.draft != u.prev).then(|| (u.draft.clone(), u.prev.clone())))
    else {
        return;
    };
    let accepted = apply_draft(&d, &prev);
    if d.cfg.dim_level_pct != prev.cfg.dim_level_pct && !SHOTS.load(Ordering::Relaxed) {
        with(preview_level);
    }
    if HK_FOCUS.load(Ordering::Relaxed) {
        with(|st| unsafe { UnregisterHotKey(st.hwnd, HOTKEY_ID) });
    }
    ui_with(|u| {
        u.draft.cfg.hotkey = accepted;
        u.prev = u.draft.clone();
        u.msg = (accepted != d.cfg.hotkey).then_some((S::HotkeyTaken, true));
    });
    SAVE_PENDING.store(true, Ordering::Relaxed);
    unsafe { SetTimer(hwnd, T_SAVE, 400, None) };
}

fn save_now(hwnd: HWND) {
    unsafe { KillTimer(hwnd, T_SAVE) };
    if SAVE_PENDING.load(Ordering::Relaxed) {
        if try_with(|st| save_settings(&st.cfg)).is_some() {
            SAVE_PENDING.store(false, Ordering::Relaxed);
        } else {
            // State занят: повтор через 400 мс (при закрытии окна запись остаётся за `save_pending`)
            unsafe { SetTimer(hwnd, T_SAVE, 400, None) };
        }
    }
}

/// Отложенная запись ini, не сделанная при закрытии окна (State был занят).
pub fn save_pending() {
    if SAVE_PENDING.load(Ordering::Relaxed) && try_with(|st| save_settings(&st.cfg)).is_some() {
        SAVE_PENDING.store(false, Ordering::Relaxed);
    }
}

fn set_msg(hwnd: HWND, m: S, red: bool) {
    ui_with(|u| u.msg = Some((m, red)));
    refresh(hwnd);
}

// ---------- действия ----------

fn activate(hwnd: HWND, id: Id) {
    match id {
        Id::Rail(s) => goto_section(hwnd, s),
        Id::Now => {
            if !SHOTS.load(Ordering::Relaxed) {
                with(blackout_now);
            }
        }
        Id::Pill(p) => toggle(hwnd, p),
        Id::Num(n) => begin_edit(hwnd, n, None),
        Id::Slider(_) | Id::None => {}
        Id::Screen(k) => screen_toggle(hwnd, k as usize),
        Id::Corner(k) => {
            let c = Corner::ALL[k as usize + 1];
            ui_with(|u| u.last_corner = c);
            change(hwnd, |d| d.cfg.corner = c);
        }
        Id::LookWin(k) => change(hwnd, |d| {
            d.cfg.taskbar_look_windows = TbLook::ALL[k as usize]
        }),
        Id::LookDesk(k) => change(hwnd, |d| {
            d.cfg.taskbar_look_desktop = TbLook::ALL[k as usize]
        }),
        Id::Led(k) => rd_led(hwnd, k),
        Id::Lang(k) => lang_changed(hwnd, k as usize),
        Id::Hotkey => begin_capture(hwnd),
        Id::Link => {
            if !SHOTS.load(Ordering::Relaxed) {
                unsafe {
                    ShellExecuteW(
                        null_mut(),
                        w("open").as_ptr(),
                        w(concat!("https://", "github.com/69666/oledoff")).as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    );
                }
            }
        }
        Id::Reset => {
            ui_with(|u| {
                u.reset_ask = true;
                u.focus = Id::ResetNo;
            });
            unsafe { SetTimer(hwnd, T_RESET, 5000, None) };
            refresh(hwnd);
        }
        Id::ResetNo => cancel_reset(hwnd),
        Id::ResetYes => {
            reset_all(hwnd);
        }
        Id::ListDel(k) => {
            change(hwnd, |d| {
                if (k as usize) < d.cfg.exclude_processes.len() {
                    d.cfg.exclude_processes.remove(k as usize);
                }
            });
        }
        Id::ListAdd(k) => {
            let Some(p) = ui_with(|u| {
                candidates(&u.running, &u.draft.cfg.exclude_processes)
                    .get(k as usize)
                    .cloned()
            })
            .flatten() else {
                return;
            };
            change(hwnd, |d| d.cfg.exclude_processes.push(p));
        }
    }
}

fn toggle(hwnd: HWND, p: Pl) {
    if matches!(p, Pl::RdStart | Pl::RdWake) {
        rd_toggled(hwnd, p);
        return;
    }
    let Some((on, lc)) = ui_with(|u| (!p.get(&u.draft, u.rd), u.last_corner)) else {
        return;
    };
    change(hwnd, |d| match p {
        Pl::Lock => d.cfg.lock_on_black = on,
        Pl::BatOn => d.cfg.battery_times = on,
        Pl::NightOn => d.cfg.night = on,
        Pl::Guard => d.cfg.mouse_guard = on,
        Pl::CornerOn => d.cfg.corner = if on { lc } else { Corner::None },
        Pl::Full => d.cfg.exclude_fullscreen = on,
        Pl::Video => d.cfg.respect_display_requests = on,
        Pl::Sound => d.cfg.sound_keeps_on = on,
        Pl::TbOn => d.cfg.taskbar_dim = on,
        Pl::Peek => d.cfg.taskbar_hide_peek = on,
        Pl::Icons => d.cfg.desktop_icons_hide = on,
        Pl::Auto => d.autostart = on,
        Pl::Tray => d.cfg.tray_icon = on,
        Pl::Pause => d.paused = on,
        Pl::RdStart | Pl::RdWake => {}
    });
}

/// Экран можно снять с гашения, пока остаётся хотя бы один гасимый.
fn screen_toggle(hwnd: HWND, k: usize) {
    if let Some(Some(v)) = ui_with(|u| toggle_screen(&u.draft.cfg.blank_screens, &u.screens, k)) {
        change(hwnd, |d| d.cfg.blank_screens = v);
    }
}

fn goto_section(hwnd: HWND, sec: u8) {
    end_input(hwnd, true);
    hide_tip();
    let running = (sec == SEC_KEEP).then(|| running_programs(hwnd));
    let scr = (sec == 0).then(screens);
    ui_with(|u| {
        u.sec = sec;
        u.scroll = [0, 0];
        u.focus = Id::Rail(sec);
        u.press = Id::None;
        if let Some(r) = running {
            u.running = r;
        }
        if let Some(s) = scr {
            u.screens = s;
        }
    });
    refresh(hwnd);
}

fn step_section(hwnd: HWND, dir: i32) {
    let Some((secs, cur)) = ui_with(|u| (sections(u.reddot.is_some()), u.sec)) else {
        return;
    };
    let i = secs.iter().position(|&s| s == cur).unwrap_or(0) as i32;
    let n = secs.len() as i32;
    let next = secs[(i + dir).rem_euclid(n) as usize];
    if next != cur {
        goto_section(hwnd, next);
    }
}

fn cancel_reset(hwnd: HWND) {
    unsafe { KillTimer(hwnd, T_RESET) };
    ui_with(|u| {
        u.reset_ask = false;
        if matches!(u.focus, Id::ResetNo | Id::ResetYes) {
            u.focus = Id::Reset;
        }
    });
    refresh(hwnd);
}

/// Все настройки к умолчанию; язык, автозапуск и задачи красной точки остаются.
fn reset_all(hwnd: HWND) {
    unsafe { KillTimer(hwnd, T_RESET) };
    ui_with(|u| {
        u.reset_ask = false;
        u.focus = Id::Reset;
        u.scroll = [0, 0];
        u.last_corner = Corner::TopRight;
    });
    change(hwnd, |d| {
        let (lang, last, log) = (d.cfg.lang, d.cfg.reddot_last, d.cfg.log);
        d.cfg = Settings {
            lang,
            reddot_last: last,
            log,
            ..Settings::default()
        };
    });
}

// ---------- ползунок, поле, сочетание ----------

fn slider_value(e: &El, x: i32, dpi: u32) -> i32 {
    let Kind::Slider { lo, hi, .. } = e.kind else {
        return 0;
    };
    let hr = sc(7, dpi);
    let tw = (e.r[2] - hr * 2).max(1);
    let v = lo + ((x - e.r[0] - hr).clamp(0, tw) * (hi - lo) + tw / 2) / tw;
    v.clamp(lo, hi)
}

fn slider_to(hwnd: HWND, sl: Sl, x: i32) {
    let Some(Some((v, cur))) = ui_with(|u| {
        u.els
            .iter()
            .find(|e| e.id == Id::Slider(sl))
            .map(|e| (slider_value(e, x, u.dpi) as u32, sl.get(&u.draft)))
    }) else {
        return;
    };
    if v != cur {
        change(hwnd, |d| sl.set(d, v));
    }
}

fn begin_edit(hwnd: HWND, n: Num, first: Option<char>) {
    end_input(hwnd, true);
    ui_with(|u| {
        u.focus = Id::Num(n);
        u.edit = Some(match first {
            Some(c) => Edit {
                n,
                buf: c.to_string(),
                sel: false,
            },
            None => Edit {
                n,
                buf: n.text(&u.draft),
                sel: true,
            },
        });
    });
    refresh(hwnd);
}

/// Закончить правку числа или запись сочетания. `apply`: принять введённое.
fn end_input(hwnd: HWND, apply: bool) {
    let e = ui_with(|u| u.edit.take()).flatten();
    if let Some(e) = e {
        let (lo, hi, _) = e.n.range();
        let v = if e.n.is_time() {
            parse_time_input(&e.buf).map(i64::from)
        } else {
            e.buf.parse::<i64>().ok().map(|v| v.clamp(lo, hi))
        };
        if let (true, Some(v)) = (apply, v) {
            if ui_with(|u| e.n.get(&u.draft)) != Some(v) {
                change(hwnd, |d| e.n.set(d, v));
            }
        } else if apply && e.n.is_time() {
            ui_with(|u| u.msg = Some((S::TimeFormat, true)));
        }
        refresh(hwnd);
    }
    if ui_with(|u| u.capture) == Some(true) {
        end_capture(hwnd);
    }
}

/// Время из поля: `7`, `0700`, `7:5`, `07:05`; иначе None (поле вернёт прежнее значение).
fn parse_time_input(s: &str) -> Option<u32> {
    let num = |t: &str, max: usize| {
        (!t.is_empty() && t.len() <= max && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse::<u32>().ok())
            .flatten()
    };
    let (h, m) = match s.split_once(':') {
        Some((h, m)) => (num(h, 2)?, num(m, 2)?),
        None if s.len() <= 2 => (num(s, 2)?, 0),
        None if s.len() <= 4 => {
            let (h, m) = s.split_at(s.len() - 2);
            (num(h, 2)?, num(m, 2)?)
        }
        None => return None,
    };
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn begin_capture(hwnd: HWND) {
    end_input(hwnd, true);
    if !SHOTS.load(Ordering::Relaxed) {
        HK_FOCUS.store(true, Ordering::Relaxed);
        try_with(|st| unsafe { UnregisterHotKey(st.hwnd, HOTKEY_ID) });
    }
    ui_with(|u| {
        u.capture = true;
        u.focus = Id::Hotkey;
    });
    refresh(hwnd);
}

fn end_capture(hwnd: HWND) {
    if HK_FOCUS.swap(false, Ordering::Relaxed) {
        try_with(|st| {
            register_hotkey(st);
        });
    }
    // Alt зажат: хвост нажатия (WM_SYSCHAR, WM_SYSKEYUP) глотаем, иначе Windows звякнет
    EAT_SYS.store(mod_down(VK_MENU), Ordering::Relaxed);
    ui_with(|u| u.capture = false);
    refresh(hwnd);
}

fn mod_down(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

/// Нажатие в режиме записи сочетания; true - клавиша поглощена.
fn capture_key(hwnd: HWND, vk: u32) -> bool {
    let mods = mod_down(VK_CONTROL) as u32 * 2
        + mod_down(VK_MENU) as u32
        + mod_down(VK_SHIFT) as u32 * 4
        + (mod_down(VK_LWIN) || mod_down(VK_RWIN)) as u32 * 8;
    match vk {
        0x1b => end_capture(hwnd),
        0x08 | 0x2e => {
            change(hwnd, |d| d.cfg.hotkey = None);
            end_capture(hwnd);
        }
        _ if capture_ignored(vk) => {}
        0x09 if mods & !4 == 0 => return false,
        _ => match capture_verdict(vk, mods) {
            Capture::Accept(h) => {
                change(hwnd, |d| d.cfg.hotkey = Some(h));
                end_capture(hwnd);
            }
            Capture::Reserved => set_msg(hwnd, S::HotkeyReserved, true),
            Capture::NeedMod => set_msg(hwnd, S::HotkeyNeedMod, true),
        },
    }
    true
}

/// Клавиши, которые не бывают частью сочетания: модификаторы, замки, браузерные и медиа, IME.
fn capture_ignored(vk: u32) -> bool {
    matches!(vk, 0x10..=0x12 | 0x14 | 0x5b | 0x5c | 0x90 | 0x91 | 0xa0..=0xb7 | 0xe5 | 0xff)
}

/// Итог нажатия при записи: записать, «занято Windows» или «нужен Ctrl/Alt и допустимая клавиша».
#[derive(Debug, PartialEq)]
enum Capture {
    Accept(Hotkey),
    Reserved,
    NeedMod,
}

fn capture_verdict(vk: u32, mods: u32) -> Capture {
    if mods & 8 != 0 {
        return Capture::Reserved;
    }
    match hotkey_from_keys(vk, mods) {
        Some(h) if windows_reserved(h) => Capture::Reserved,
        Some(h) => Capture::Accept(h),
        None => Capture::NeedMod,
    }
}

/// Сочетание из нажатой клавиши и модификаторов (MOD_*: Alt=1, Ctrl=2, Shift=4, Win=8) при записи в окне.
/// Нужен Ctrl или Alt (Win отсеивает `capture_verdict`); клавиши - только те, что понимает ini (`hotkey_text`).
fn hotkey_from_keys(vk: u32, mods: u32) -> Option<Hotkey> {
    let key_ok = matches!(vk, 0x30..=0x39 | 0x41..=0x5A | 0x70..=0x87 | 0x20 | 0x0D | 0x09);
    (key_ok && mods & 0b1011 != 0).then_some(Hotkey { mods, vk })
}

/// Сочетания, которые Windows и программы используют сами (переключение вкладок, меню окна, закрытие).
fn windows_reserved(h: Hotkey) -> bool {
    let ctrl = h.mods & 2 != 0 && matches!(h.vk, 0x09 | 0x0D | 0x20);
    let alt = h.mods & 1 != 0 && matches!(h.vk, 0x09 | 0x0D | 0x20 | 0x73);
    ctrl || alt
}

// ---------- язык ----------

/// Нажата кнопка языка: записать его явно (вместо `auto`).
fn lang_changed(hwnd: HWND, k: usize) {
    let (_, pref, lang) = LANGS[k];
    let Some(was) = ui_with(|u| u.draft.cfg.lang) else {
        return;
    };
    if pref == was {
        return;
    }
    change(hwnd, |d| d.cfg.lang = pref);
    let note = monitor_timeout_text(lang);
    ui_with(|u| {
        u.monitor_note = note;
        let (cw, ch) = client_px(u.dpi);
        u.cv = Canvas::new(cw, ch, u.dpi, lang);
    });
    unsafe { SetWindowTextW(hwnd, w(tr(lang, S::Title)).as_ptr()) };
    refresh(hwnd);
}

// ---------- красная точка ----------

/// Сообщение о том, что запуск с повышением не состоялся.
fn rd_denied(hwnd: HWND, err: u32) {
    let m = if err == ERROR_CANCELLED_CODE {
        S::RdDenied
    } else {
        S::RdFailed
    };
    set_msg(hwnd, m, true);
}

fn rd_led(hwnd: HWND, k: u8) {
    if SHOTS.load(Ordering::Relaxed) {
        return;
    }
    let Some(exe) = ui_with(|u| u.reddot.clone()).flatten() else {
        return;
    };
    let led = [reddot::Led::Off, reddot::Led::On, reddot::Led::Blink][k as usize % 3];
    match reddot::send_led(&exe, led) {
        Ok(()) => {
            change(hwnd, |d| d.cfg.reddot_last = DotState::parse(led.arg()));
            set_msg(hwnd, S::RdSent, false);
        }
        Err(e) => rd_denied(hwnd, e),
    }
}

fn rd_toggled(hwnd: HWND, p: Pl) {
    if SHOTS.load(Ordering::Relaxed) {
        return;
    }
    let Some(exe) = ui_with(|u| u.reddot.clone()).flatten() else {
        return;
    };
    let Some(cur) = ui_with(|u| u.rd) else {
        return;
    };
    let want = reddot::TaskState {
        start: cur.start != (p == Pl::RdStart),
        wake: cur.wake != (p == Pl::RdWake),
    };
    match reddot::start_change(want, &exe) {
        Ok(pd) => {
            ui_with(|u| u.pending = Some(pd));
            unsafe { SetTimer(hwnd, T_TASK, 250, None) };
            refresh(hwnd);
        }
        Err(e) => rd_denied(hwnd, e),
    }
}

/// Процесс schtasks с повышением завершился: прочитать задачу заново и показать, что получилось.
fn rd_tick(hwnd: HWND) {
    if ui_with(|u| u.pending.as_ref().is_some_and(|p| p.done())) != Some(true) {
        return;
    }
    unsafe { KillTimer(hwnd, T_TASK) };
    let Some(Some(p)) = ui_with(|u| u.pending.take()) else {
        return;
    };
    let want = p.want;
    drop(p);
    let now = reddot::query_state();
    ui_with(|u| u.rd = now);
    set_msg(
        hwnd,
        if now == want {
            S::RdTaskDone
        } else {
            S::RdTaskFail
        },
        now != want,
    );
}

// ---------- подсказки ----------

fn tip_text_size(text: &str, dpi: u32) -> (i32, i32) {
    unsafe {
        let dc = GetDC(null_mut());
        let f = tip_font(dpi);
        let o = SelectObject(dc, f);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: sc(300, dpi),
            bottom: 0,
        };
        DrawTextW(
            dc,
            w(text).as_ptr(),
            -1,
            &mut r,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
        );
        SelectObject(dc, o);
        DeleteObject(f);
        ReleaseDC(null_mut(), dc);
        (r.right + sc(20, dpi), r.bottom + sc(14, dpi))
    }
}

fn tip_font(dpi: u32) -> HFONT {
    unsafe {
        CreateFontW(
            -((12 * dpi as i32 + 48) / 96),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            w(paint::face(
                ui_with(|u| lang_of(&u.draft.cfg)).unwrap_or(Lang::En),
            ))
            .as_ptr(),
        )
    }
}

fn hide_tip() {
    let h = ui_with(|u| {
        u.tip_for = None;
        std::mem::replace(&mut u.tip_win, null_mut())
    });
    if let Some(h) = h {
        if !h.is_null() {
            unsafe { DestroyWindow(h) };
        }
    }
}

fn show_tip(hwnd: HWND) {
    let Some(Some((tip, dpi, lang))) =
        ui_with(|u| u.tip_for.map(|t| (t, u.dpi, lang_of(&u.draft.cfg))))
    else {
        return;
    };
    let text = tr(lang, tip);
    let (tw, th) = tip_text_size(text, dpi);
    unsafe {
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let (mut x, mut y) = (pt.x + sc(14, dpi), pt.y + sc(20, dpi));
        if x + tw > mi.rcWork.right {
            x = mi.rcWork.right - tw;
        }
        if y + th > mi.rcWork.bottom {
            y = pt.y - th - sc(8, dpi);
        }
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w("OledOffTip").as_ptr(),
            w(text).as_ptr(),
            WS_POPUP,
            x,
            y,
            tw,
            th,
            hwnd,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if h.is_null() {
            return;
        }
        SetWindowLongPtrW(h, GWLP_USERDATA, dpi as isize);
        ShowWindow(h, SW_SHOWNOACTIVATE);
        ui_with(|u| u.tip_win = h);
    }
}

unsafe extern "system" fn tip_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(h, &mut ps);
            let dpi = (GetWindowLongPtrW(h, GWLP_USERDATA) as u32).max(96);
            let mut rc: RECT = zeroed();
            GetClientRect(h, &mut rc);
            SetDCBrushColor(dc, HOVER);
            FillRect(dc, &rc, GetStockObject(DC_BRUSH) as HBRUSH);
            SetDCBrushColor(dc, LINE);
            FrameRect(dc, &rc, GetStockObject(DC_BRUSH) as HBRUSH);
            let f = tip_font(dpi);
            let o = SelectObject(dc, f);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, FG);
            let mut tr_ = RECT {
                left: rc.left + sc(10, dpi),
                top: rc.top + sc(7, dpi),
                right: rc.right - sc(10, dpi),
                bottom: rc.bottom - sc(7, dpi),
            };
            let mut buf = [0u16; 512];
            GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
            DrawTextW(dc, buf.as_ptr(), -1, &mut tr_, DT_WORDBREAK | DT_NOPREFIX);
            SelectObject(dc, o);
            DeleteObject(f);
            EndPaint(h, &ps);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

// ---------- мышь и клавиатура ----------

fn lp_xy(lp: LPARAM) -> (i32, i32) {
    (
        (lp & 0xffff) as i16 as i32,
        ((lp >> 16) & 0xffff) as i16 as i32,
    )
}

fn on_move(hwnd: HWND, x: i32, y: i32, left: bool) {
    if let Some(sl) = ui_with(|u| u.drag).flatten() {
        if left {
            slider_to(hwnd, sl, x);
            return;
        }
        // кнопку отпустили вне окна, а захват потерян: ползунок не «залипает»
        ui_with(|u| u.drag = None);
    }
    let Some((changed, tip, need_track)) = ui_with(|u| {
        let id = hit(&u.els, x, y);
        let tip = u
            .els
            .iter()
            .find(|e| e.kind == Kind::Zone && inside(e.r, x, y))
            .and_then(|e| e.tip);
        let need = !u.track;
        u.track = true;
        let ch = id != u.hover;
        u.hover = id;
        if ch {
            u.dirty = true;
        }
        (ch, tip, need)
    }) else {
        return;
    };
    if need_track {
        let mut t = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe { TrackMouseEvent(&mut t) };
    }
    if changed {
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
    let same = ui_with(|u| same_tip(u.tip_for, tip)) == Some(true);
    if !same {
        hide_tip();
        if tip.is_some() {
            ui_with(|u| u.tip_for = tip);
            unsafe { SetTimer(hwnd, T_TIP, 450, None) };
        } else {
            unsafe { KillTimer(hwnd, T_TIP) };
        }
    }
}

fn on_down(hwnd: HWND, x: i32, y: i32) {
    unsafe { SetFocus(hwnd) };
    hide_tip();
    let Some((id, editing)) = ui_with(|u| {
        u.kbd = false;
        (hit(&u.els, x, y), u.edit.as_ref().map(|e| e.n))
    }) else {
        return;
    };
    if editing.is_some_and(|n| id != Id::Num(n))
        || (ui_with(|u| u.capture) == Some(true) && id != Id::Hotkey)
    {
        end_input(hwnd, true);
    }
    match id {
        Id::Slider(sl) => {
            ui_with(|u| {
                u.drag = Some(sl);
                u.focus = id;
            });
            unsafe { SetCapture(hwnd) };
            slider_to(hwnd, sl, x);
        }
        Id::Num(n) => {
            if editing != Some(n) {
                begin_edit(hwnd, n, None);
            }
        }
        Id::Hotkey => {
            if ui_with(|u| u.capture) != Some(true) {
                begin_capture(hwnd);
            }
        }
        Id::None => refresh(hwnd),
        _ => {
            ui_with(|u| {
                u.press = id;
                u.focus = id;
            });
            refresh(hwnd);
        }
    }
}

fn on_up(hwnd: HWND, x: i32, y: i32) {
    unsafe { ReleaseCapture() };
    let Some((press, id)) = ui_with(|u| {
        u.drag = None;
        (std::mem::replace(&mut u.press, Id::None), hit(&u.els, x, y))
    }) else {
        return;
    };
    if press != Id::None && press == id {
        activate(hwnd, id);
    }
    refresh(hwnd);
}

/// Шаг колеса: `acc` - накопленная дельта (120 = строка, вверх положительная). Возвращает новую
/// прокрутку и накопитель; смена направления и упор в край его обнуляют.
fn wheel_scroll(cur: usize, max: usize, acc: i32, delta: i32) -> (usize, i32) {
    let acc = if acc != 0 && (acc > 0) != (delta > 0) {
        delta
    } else {
        acc + delta
    };
    let rows = acc / 120;
    let next = if rows >= 0 {
        cur.saturating_sub(rows as usize)
    } else {
        (cur + rows.unsigned_abs() as usize).min(max)
    };
    let edge = next == 0 && rows >= 0 || next == max && rows <= 0;
    (next, if rows != 0 && edge { 0 } else { acc % 120 })
}

fn on_wheel(hwnd: HWND, wp: WPARAM, lp: LPARAM) {
    let delta = ((wp >> 16) & 0xffff) as i16 as i32;
    let mut pt = POINT {
        x: (lp & 0xffff) as i16 as i32,
        y: ((lp >> 16) & 0xffff) as i16 as i32,
    };
    unsafe { ScreenToClient(hwnd, &mut pt) };
    let moved = ui_with(|u| {
        let boxes: Vec<[i32; 4]> = u
            .els
            .iter()
            .filter(|e| e.kind == Kind::Box)
            .map(|e| e.r)
            .collect();
        let i = boxes.iter().position(|r| inside(*r, pt.x, pt.y))?;
        let len = if i == 0 {
            u.draft.cfg.exclude_processes.len()
        } else {
            candidates(&u.running, &u.draft.cfg.exclude_processes).len()
        };
        let rows = ((boxes[i][3] - sc(4, u.dpi)) / sc(LIST_ROW, u.dpi)).max(1) as usize;
        let max = len.saturating_sub(rows);
        let cur = u.scroll[i].min(max);
        let (next, acc) = wheel_scroll(cur, max, u.wheel[i], delta);
        u.wheel[i] = acc;
        u.scroll[i] = next;
        Some(())
    });
    if moved == Some(Some(())) {
        refresh(hwnd);
    }
}

fn focus_step(hwnd: HWND, dir: i32) {
    end_input(hwnd, true);
    ui_with(|u| {
        let mut order = vec![Id::Rail(u.sec)];
        order.extend(u.els.iter().filter(|e| focusable(e)).map(|e| e.id));
        let n = order.len() as i32;
        let cur = order
            .iter()
            .position(|&i| i == u.focus)
            .map_or(-1, |p| p as i32);
        let next = if cur < 0 {
            if dir > 0 {
                0
            } else {
                n - 1
            }
        } else {
            (cur + dir).rem_euclid(n)
        };
        u.focus = order[next as usize];
        u.kbd = true;
    });
    hide_tip();
    refresh(hwnd);
}

fn nudge(hwnd: HWND, dir: i64, shift: bool) {
    let Some(f) = ui_with(|u| u.focus) else {
        return;
    };
    match f {
        Id::Slider(sl) => {
            let Some(cur) = ui_with(|u| sl.get(&u.draft) as i64) else {
                return;
            };
            let v = (cur + dir * if shift { 10 } else { 1 }).clamp(10, 90) as u32;
            if v as i64 != cur {
                change(hwnd, |d| sl.set(d, v));
            }
        }
        Id::Num(n) => {
            let (lo, hi, step) = n.range();
            let Some(cur) = ui_with(|u| n.get(&u.draft)) else {
                return;
            };
            let v = (cur + dir * step).clamp(lo, hi);
            if v != cur {
                change(hwnd, |d| n.set(d, v));
            }
        }
        _ => {}
    }
}

/// Нажатие клавиши; true - обработана.
fn on_key(hwnd: HWND, vk: u32) -> bool {
    if ui_with(|u| u.capture) == Some(true) && capture_key(hwnd, vk) {
        return true;
    }
    let ctrl = mod_down(VK_CONTROL);
    let shift = mod_down(VK_SHIFT);
    let editing = ui_with(|u| u.edit.is_some()) == Some(true);
    match vk {
        0x1b => {
            if editing {
                end_input(hwnd, false);
            } else if ui_with(|u| u.reset_ask) == Some(true) {
                cancel_reset(hwnd);
            } else {
                unsafe { DestroyWindow(hwnd) };
            }
        }
        0x09 => {
            if ctrl {
                step_section(hwnd, if shift { -1 } else { 1 });
            } else {
                focus_step(hwnd, if shift { -1 } else { 1 });
            }
        }
        0x0d | 0x20 => {
            if editing {
                if vk == 0x0d {
                    end_input(hwnd, true);
                }
            } else if let Some(f) = ui_with(|u| {
                u.kbd = true;
                u.focus
            }) {
                let off = ui_with(|u| u.els.iter().any(|e| e.id == f && !e.on)) == Some(true);
                if !matches!(f, Id::Rail(_)) && !off {
                    activate(hwnd, f);
                }
            }
        }
        0x26 | 0x28 => {
            let dir = if vk == 0x26 { -1 } else { 1 };
            match ui_with(|u| u.focus) {
                Some(Id::Rail(_)) => step_section(hwnd, dir as i32),
                Some(Id::Num(_)) if !editing => nudge(hwnd, -dir, false),
                _ => {}
            }
            ui_with(|u| u.kbd = true);
            refresh(hwnd);
        }
        0x25 | 0x27 => {
            if !editing {
                nudge(hwnd, if vk == 0x25 { -1 } else { 1 }, shift);
            }
            ui_with(|u| u.kbd = true);
            refresh(hwnd);
        }
        _ => return false,
    }
    true
}

fn on_char(hwnd: HWND, ch: u32) {
    let c = char::from_u32(ch).unwrap_or('\0');
    let Some(editing) = ui_with(|u| u.edit.as_ref().map(|e| e.n)) else {
        return;
    };
    match editing {
        Some(n) => {
            ui_with(|u| {
                let Some(e) = u.edit.as_mut() else { return };
                let max = if n.is_time() || n.range().1 >= 10_000 {
                    5
                } else {
                    4
                };
                if c == '\u{8}' {
                    if e.sel {
                        e.buf.clear();
                        e.sel = false;
                    } else {
                        e.buf.pop();
                    }
                } else if c.is_ascii_digit() || (c == ':' && n.is_time() && !e.buf.contains(':')) {
                    if e.sel {
                        e.buf.clear();
                        e.sel = false;
                    }
                    if e.buf.len() < max {
                        e.buf.push(c);
                    }
                }
            });
            refresh(hwnd);
        }
        None => {
            if c.is_ascii_digit() {
                if let Some(Id::Num(n)) = ui_with(|u| u.focus) {
                    begin_edit(hwnd, n, Some(c));
                }
            }
        }
    }
}

// ---------- окно ----------

pub fn open() {
    unsafe {
        let existing = SETTINGS_HWND.load(Ordering::Relaxed) as HWND;
        if !existing.is_null() {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            return;
        }
        if !TIP_CLASS.swap(true, Ordering::Relaxed) {
            let tip_class = w("OledOffTip");
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(tip_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: GetModuleHandleW(null()),
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: tip_class.as_ptr(),
                hIconSm: null_mut(),
            });
        }
        let ov = DPI_OVERRIDE.load(Ordering::Relaxed);
        let dpi = if ov != 0 { ov } else { GetDpiForSystem() };
        let shots = SHOTS.load(Ordering::Relaxed);
        // в режиме снимков состояние только читается: `check` пересоздаёт задачу автозапуска
        let autostart = if shots {
            autostart::enabled(instance())
        } else {
            autostart::check(instance())
        };
        let draft = with(|st| Draft {
            cfg: st.cfg.clone(),
            autostart,
            paused: st.paused,
        });
        let lang = lang_of(&draft.cfg);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(
            0,
            w("OledOffSettings").as_ptr(),
            w(tr(lang, S::Title)).as_ptr(),
            style,
            0,
            0,
            100,
            100,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const _, 4);
        let (icon, icon_big) = with(|st| (st.icon, st.icon_big));
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon_big as isize);
        let led = reddot::led_exe();
        let secs = sections(led.is_some());
        let so = SECTION_OVERRIDE.load(Ordering::Relaxed) as u8;
        let sec = if secs.contains(&so) { so } else { 0 };
        let (cw, ch) = client_px(dpi);
        let running = if sec == SEC_KEEP {
            running_programs(hwnd)
        } else {
            Vec::new()
        };
        let last_corner = if draft.cfg.corner == Corner::None {
            Corner::TopRight
        } else {
            draft.cfg.corner
        };
        let ui = Ui {
            dpi,
            cv: Canvas::new(cw, ch, dpi, lang),
            els: Vec::new(),
            dirty: true,
            prev: draft.clone(),
            draft,
            sec,
            screens: screens(),
            running,
            scroll: [0, 0],
            wheel: [0, 0],
            hover: Id::None,
            press: Id::None,
            focus: Id::Rail(sec),
            kbd: false,
            track: false,
            drag: None,
            edit: None,
            capture: false,
            reset_ask: false,
            last_corner,
            monitor_note: monitor_timeout_text(lang),
            note: String::new(),
            msg: None,
            rd: if led.is_some() && !shots {
                reddot::query_state()
            } else {
                Default::default()
            },
            reddot: led,
            pending: None,
            tip_for: None,
            tip_win: null_mut(),
        };
        UI.with(|u| *u.borrow_mut() = Some(ui));
        ui_with(relayout);
        SETTINGS_HWND.store(hwnd as isize, Ordering::Relaxed);
        let (sw, sh) = screen_size();
        let (ww, wh) = outer_size(hwnd, dpi);
        SetWindowPos(
            hwnd,
            null_mut(),
            (sw - ww) / 2,
            ((sh - wh) / 2).max(0),
            ww,
            wh,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let real = GetDpiForWindow(hwnd);
        if ov == 0 && real != 0 && real != dpi {
            apply_dpi(hwnd, real, None);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        UpdateWindow(hwnd);
    }
}

/// Выход программы: закрыть окно настроек (WM_DESTROY пишет отложенный ini, сброс Ui удаляет
/// временный XML красной точки). Вызывать вне `with`.
pub fn close() {
    let h = SETTINGS_HWND.load(Ordering::Relaxed) as HWND;
    if !h.is_null() {
        unsafe { DestroyWindow(h) };
    }
}

fn outer_size(hwnd: HWND, dpi: u32) -> (i32, i32) {
    unsafe {
        let (cw, ch) = client_px(dpi);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: cw,
            bottom: ch,
        };
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        // рамка и заголовок рисуются в масштабе монитора окна (при `--dpi` он отличается от dpi раскладки)
        let frame_dpi = GetDpiForWindow(hwnd).max(96);
        AdjustWindowRectExForDpi(&mut r, style, 0, 0, frame_dpi);
        (r.right - r.left, r.bottom - r.top)
    }
}

fn apply_dpi(hwnd: HWND, dpi: u32, pos: Option<(i32, i32)>) {
    let (cw, ch) = client_px(dpi);
    ui_with(|u| {
        u.dpi = dpi;
        u.cv = Canvas::new(cw, ch, dpi, lang_of(&u.draft.cfg));
    });
    refresh(hwnd);
    let (ww, wh) = outer_size(hwnd, dpi);
    unsafe {
        match pos {
            Some((x, y)) => SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                ww,
                wh,
                SWP_NOZORDER | SWP_NOACTIVATE,
            ),
            None => SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                ww,
                wh,
                SWP_NOZORDER | SWP_NOMOVE | SWP_NOACTIVATE,
            ),
        };
    }
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        let drawn = ui_with(|u| {
            let (w, h) = client_px(u.dpi);
            if u.dirty {
                let v = Vis {
                    hover: u.hover,
                    press: u.press,
                    focus: u.focus,
                    kbd: u.kbd,
                    sel: u.edit.as_ref().is_some_and(|e| e.sel),
                };
                u.cv.draw(&u.els, &v, w, h);
                u.dirty = false;
            }
            BitBlt(hdc, 0, 0, w, h, u.cv.dc, 0, 0, SRCCOPY);
        });
        EndPaint(hwnd, &ps);
        if drawn.is_none() {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

pub unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = lp_xy(lp);
            on_move(hwnd, x, y, wp & 1 != 0);
            0
        }
        WM_CAPTURECHANGED => {
            ui_with(|u| u.drag = None);
            0
        }
        WM_MOUSELEAVE => {
            hide_tip();
            KillTimer(hwnd, T_TIP);
            ui_with(|u| {
                u.track = false;
                u.hover = Id::None;
                u.dirty = true;
            });
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lp_xy(lp);
            on_down(hwnd, x, y);
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = lp_xy(lp);
            on_up(hwnd, x, y);
            0
        }
        WM_MOUSEWHEEL => {
            on_wheel(hwnd, wp, lp);
            0
        }
        WM_SETCURSOR => {
            if ui_with(|u| u.hover == Id::Link) == Some(true) && (lp & 0xffff) as u32 == HTCLIENT {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_SYSKEYDOWN if EAT_SYS.load(Ordering::Relaxed) => 0,
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if on_key(hwnd, wp as u32) {
                0
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_SYSKEYUP | WM_KEYUP | WM_SYSCHAR
            if EAT_SYS.load(Ordering::Relaxed) || ui_with(|u| u.capture) == Some(true) =>
        {
            if wp == VK_MENU as usize && msg != WM_SYSCHAR {
                EAT_SYS.store(false, Ordering::Relaxed);
            }
            0
        }
        WM_CHAR => {
            on_char(hwnd, wp as u32);
            0
        }
        WM_KILLFOCUS => {
            EAT_SYS.store(false, Ordering::Relaxed);
            PostMessageW(hwnd, WM_END_INPUT, 0, 0);
            0
        }
        WM_END_INPUT => {
            if GetFocus() != hwnd {
                end_input(hwnd, true);
            }
            0
        }
        WM_ACTIVATE => {
            if (wp & 0xffff) as u32 != WA_INACTIVE {
                // пауза могла смениться из меню трея
                if let Some(p) = try_with(|st| st.paused) {
                    let changed = ui_with(|u| {
                        let c = u.draft.paused != p;
                        u.draft.paused = p;
                        u.prev.paused = p;
                        c
                    });
                    if changed == Some(true) {
                        refresh(hwnd);
                    }
                }
            } else {
                hide_tip();
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_DISPLAYCHANGE => {
            let s = screens();
            ui_with(|u| u.screens = s);
            refresh(hwnd);
            0
        }
        WM_TIMER => {
            match wp {
                T_TASK => rd_tick(hwnd),
                T_TIP => {
                    KillTimer(hwnd, T_TIP);
                    show_tip(hwnd);
                }
                T_RESET => cancel_reset(hwnd),
                _ => save_now(hwnd),
            }
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            apply_dpi(hwnd, (wp & 0xffff) as u32, Some((r.left, r.top)));
            0
        }
        WM_DESTROY => {
            EAT_SYS.store(false, Ordering::Relaxed);
            hide_tip();
            // набранное в поле принять; State занят (конец сеанса посреди `with`) - отбросить
            if try_with(|_| ()).is_some() {
                end_input(hwnd, true);
            } else {
                ui_with(|u| u.edit = None);
            }
            save_now(hwnd);
            SETTINGS_HWND.store(0, Ordering::Relaxed);
            if HK_FOCUS.swap(false, Ordering::Relaxed) {
                try_with(|st| register_hotkey(st));
            }
            if SHOTS.load(Ordering::Relaxed) {
                PostQuitMessage(0);
            }
            0
        }
        WM_NCDESTROY => {
            // без State: он может быть занят, а сброс памяти терять не нужно
            SetTimer(OVERLAY.load(Ordering::Relaxed) as HWND, T_TRIM, 500, None);
            UI.with(|u| {
                if let Ok(mut b) = u.try_borrow_mut() {
                    *b = None;
                }
            });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_input_forms() {
        let ok = |s: &str, m: u32| assert_eq!(parse_time_input(s), Some(m), "{s}");
        ok("7", 420);
        ok("0700", 420);
        ok("7:5", 425);
        ok("07:05", 425);
        ok("23:59", 1439);
        ok("700", 420);
        ok("0", 0);
        for bad in [
            "", "24:00", ":30", "7:", "12:60", "2400", "99", "1:234", "::",
        ] {
            assert_eq!(parse_time_input(bad), None, "{bad}");
        }
    }

    #[test]
    fn hotkey_capture_rules() {
        let b = b'B' as u32;
        assert_eq!(hotkey_from_keys(b, 1 | 2), Some(Hotkey { mods: 3, vk: b }));
        assert_eq!(
            hotkey_from_keys(0x7B, 2 | 4),
            Some(Hotkey { mods: 6, vk: 0x7B })
        );
        assert_eq!(
            hotkey_from_keys(0x20, 8),
            Some(Hotkey { mods: 8, vk: 0x20 })
        );
        // занято Windows
        for (mods, vk) in [
            (2, 0x09),
            (2, 0x0D),
            (2, 0x20),
            (1, 0x09),
            (1, 0x20),
            (1, 0x0D),
            (1, 0x73),
        ] {
            assert!(windows_reserved(Hotkey { mods, vk }));
        }
        assert!(!windows_reserved(Hotkey { mods: 3, vk: b }));
        assert!(!windows_reserved(Hotkey { mods: 1, vk: 0x72 }));
        // без модификатора и с одним Shift - нельзя
        assert_eq!(hotkey_from_keys(b, 0), None);
        assert_eq!(hotkey_from_keys(b, 4), None);
        // клавиш, которых нет в ini (стрелки, Esc, Backspace), - нельзя
        assert_eq!(hotkey_from_keys(0x25, 2), None);
        assert_eq!(hotkey_from_keys(0x1B, 2), None);
        assert_eq!(hotkey_from_keys(0x08, 2), None);
        // всё принятое переживает ini
        for vk in [0x30, 0x41, 0x5A, 0x70, 0x87, 0x20, 0x0D, 0x09] {
            let h = hotkey_from_keys(vk, 2).unwrap();
            assert_eq!(parse_hotkey(&hotkey_text(h)), Some(h));
        }
    }

    #[test]
    fn capture_verdicts() {
        let b = 0x42;
        let acc = |mods, vk| capture_verdict(vk, mods);
        assert_eq!(acc(3, 0x4A), Capture::Accept(Hotkey { mods: 3, vk: 0x4A }));
        assert_eq!(acc(3, b), Capture::Accept(Hotkey { mods: 3, vk: b }));
        assert_eq!(acc(1, 0x73), Capture::Reserved);
        assert_eq!(acc(2, 0x09), Capture::Reserved);
        assert_eq!(acc(1, 0x20), Capture::Reserved);
        assert_eq!(acc(2, 0x20), Capture::Reserved);
        assert_eq!(acc(8, 0x7B), Capture::Reserved);
        assert_eq!(acc(8, 0x4A), Capture::Reserved);
        assert_eq!(acc(10, 0x4A), Capture::Reserved);
        assert_eq!(acc(0, 0x78), Capture::NeedMod);
        assert_eq!(acc(4, 0x4A), Capture::NeedMod);
        assert_eq!(acc(2, 0x25), Capture::NeedMod);
    }

    #[test]
    fn ignored_keys() {
        for vk in [
            0x10, 0x11, 0x12, 0x14, 0x5b, 0x5c, 0x90, 0x91, 0xa0, 0xa5, 0xa6, 0xb7, 0xe5, 0xff,
        ] {
            assert!(capture_ignored(vk), "{vk:#x}");
        }
        for vk in [0x41, 0x30, 0x70, 0x20, 0x25, 0x09, 0x1b, 0xb8] {
            assert!(!capture_ignored(vk), "{vk:#x}");
        }
    }

    #[test]
    fn wheel_steps() {
        // вниз положительная прокрутка растёт, дельта колеса отрицательная
        assert_eq!(wheel_scroll(3, 20, 0, -120), (4, 0));
        assert_eq!(wheel_scroll(3, 20, 0, 120), (2, 0));
        let (mut cur, mut acc) = (0, 0);
        for _ in 0..2 {
            (cur, acc) = wheel_scroll(cur, 20, acc, -40);
            assert_eq!(cur, 0);
        }
        (cur, acc) = wheel_scroll(cur, 20, acc, -40);
        assert_eq!((cur, acc), (1, 0));
        assert_eq!(wheel_scroll(0, 20, 0, -1200), (10, 0));
        assert_eq!(wheel_scroll(15, 20, 0, -1200), (20, 0));
        let (c, a) = wheel_scroll(5, 20, 0, 60);
        assert_eq!(wheel_scroll(c, 20, a, -60), (5, -60));
        assert_eq!(wheel_scroll(0, 0, 0, -120), (0, 0));
        assert_eq!(wheel_scroll(5, 20, 60, -120), (6, 0));
        // упор в край сбрасывает накопитель
        assert_eq!(wheel_scroll(0, 20, 60, 120), (0, 0));
    }
}
