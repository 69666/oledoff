#![windows_subsystem = "windows"]

mod audio;
mod autostart;
mod i18n;
mod icons;
mod logic;
mod reddot;
mod settings_ui;
mod taskbar;

use i18n::{tr, Lang, S};
use logic::*;
use std::cell::RefCell;
use std::io::Write;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount, GetTickCount64};
use windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Input::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const T_IDLE: usize = 1;
const T_POLL: usize = 2;
const T_FADE: usize = 3;
const T_TB: usize = 4;
const T_TBFADE: usize = 5;
const T_PREV: usize = 6;
const T_TRIM: usize = 7;
const T_TBFAST: usize = 8;
/// lock_on_black: выключить монитор через секунду после блокировки, one-shot.
const T_MONOFF: usize = 9;
const WM_TRAY: u32 = WM_APP + 1;
const HOTKEY_ID: i32 = 1;
const WAKE_FADE_MS: u32 = 150;
const MANUAL_GRACE_MS: u64 = 700;
/// Угол экрана: рука ещё на мыши.
const CORNER_GRACE_MS: u64 = 1500;
const RECENT_INPUT_MS: u64 = 2000;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

const CMD_NOW: u32 = 1;
const CMD_PAUSE: u32 = 2;
const CMD_AUTOSTART: u32 = 3;
const CMD_SETTINGS: u32 = 4;
const CMD_EXIT: u32 = 6;
const WM_OPEN_SETTINGS: u32 = WM_APP + 2;
/// Событие питания, отложенное, пока State был занят: wParam - `PowerEvent::code`, lParam - поколение.
const WM_POWER_LATE: u32 = WM_APP + 3;
/// Смена активного окна, отложенная, пока State был занят: wParam - новое активное окно.
const WM_FG_LATE: u32 = WM_APP + 4;
/// lock_on_black: заблокировать вне займа State.
const WM_LOCK: u32 = WM_APP + 5;
const COLOR_BTNFACE_BRUSH: isize = 16;

/// Отладка (`--shots`): окно настроек для снимков, без горячей клавиши, панели, значков и автозапуска.
static SHOTS: AtomicBool = AtomicBool::new(false);
static TASKBAR_MSG: AtomicU32 = AtomicU32::new(0);
/// Читается в WM_SETCURSOR без RefCell: сообщение может прийти внутри вызова Win32 под заимствованием State.
static CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);
/// Окно-оверлей: для отложенных сообщений из мест, где State может быть занят.
static OVERLAY: AtomicIsize = AtomicIsize::new(0);
/// Поколение событий питания: отложенное событие старее последнего пришедшего не применяется.
static POWER_SEQ: AtomicU32 = AtomicU32::new(0);
/// Имя экземпляра из `--instance=` (пусто - основной): отдельные мьютекс, окно и автозапуск.
static INSTANCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn instance() -> &'static str {
    INSTANCE.get().map_or("", |s| s.as_str())
}

struct Fade {
    from: u8,
    to: u8,
    start: u64,
    dur: u32,
}

struct State {
    hwnd: HWND,
    icon: HICON,
    cfg: Settings,
    stage: Stage,
    forced: bool,
    paused: bool,
    display_on: bool,
    visible: bool,
    alpha: u8,
    fade: Option<Fade>,
    baseline: u32,
    grace_until: u64,
    skip_logged: bool,
    size: (i32, i32),
    cursor_hidden: bool,
    /// Живой показ уровня из окна настроек: стадия простоя при этом не меняется.
    preview: bool,
    tray_added: bool,
    tb: taskbar::Taskbar,
    dk: icons::Icons,
    /// Окно над чёрным оверлеем, против которого он уже поднимался (второй раз не поднимаем).
    z_blocker: HWND,
    power_notify: HPOWERNOTIFY,
    fg_hook: HWINEVENTHOOK,
    /// Идёт выход: тики и события окон ничего не меняют, только `shutdown` возвращает систему.
    closing: bool,
    /// От батареи и минута суток: читаются на T_IDLE, только при battery_times / night.
    on_battery: bool,
    minute: u32,
    /// Момент последнего настоящего ввода при входе в стадию (mouse_guard: от него считается простой).
    anchor: u32,
    /// Raw Input мыши зарегистрирован (mouse_guard, стадия != None).
    raw_on: bool,
    /// Регистрация не удалась: до конца стадии как при mouse_guard=0.
    raw_failed: bool,
    /// С прошлого опроса было событие мыши / кнопка или колесо.
    raw_seen: bool,
    raw_button: bool,
    /// Накопленный путь мыши и момент последнего движения.
    raw_dist: u32,
    raw_last_move: u64,
    /// GetMessageTime последнего WM_INPUT мыши.
    raw_time: u32,
    /// sound_keeps_on: когда последний раз был слышен звук (0 - не был).
    last_sound_ms: u64,
    /// Мониторов больше одного (SM_CMONITORS).
    multi: bool,
    /// Прямоугольник оверлея и регион из гасимых мониторов (в координатах окна; пусто - без региона).
    ov: Rect,
    ov_region: Vec<Rect>,
    /// Гасимые мониторы в координатах экрана; пусто - только основной (0,0,размер).
    blanked: Vec<Rect>,
    /// Гасятся все подключённые мониторы.
    all_blanked: bool,
    /// blank_screens, по которому посчитана геометрия.
    ov_blank: Vec<String>,
    corner: CornerHold,
    /// Заблокировано по lock_on_black; снова - только после нового ввода (тик ввода != lock_tick).
    locked: bool,
    lock_tick: u32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::new());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Для сообщений, которые Windows присылает синхронно (питание, смена экрана, события окон):
/// они могут прийти внутри `with`, пока вызов Win32 ждёт другой процесс. Занято - None.
fn try_with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().map(|mut b| f(&mut b)))
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Язык интерфейса по настройке `lang` (для `auto` - по языку интерфейса Windows).
fn lang_of(cfg: &Settings) -> Lang {
    i18n::resolve(cfg.lang, unsafe { GetUserDefaultUILanguage() })
}

fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("OledOff.exe"))
}

fn side_file(name: &str) -> PathBuf {
    exe_path().with_file_name(name)
}

fn load_settings() -> Settings {
    let path = side_file("OledOff.ini");
    let old = side_file("OledLite.ini");
    if ini_source(path.exists(), old.exists()) == IniSource::Migrate {
        let _ = std::fs::copy(&old, &path);
    }
    match std::fs::read(&path) {
        Ok(b) => parse_ini(&String::from_utf8_lossy(&b)),
        Err(_) => {
            if !SHOTS.load(Ordering::Relaxed) {
                let _ = std::fs::write(&path, to_ini(&Settings::default()));
            }
            Settings::default()
        }
    }
}

impl State {
    fn new() -> State {
        State {
            hwnd: null_mut(),
            icon: null_mut(),
            cfg: load_settings(),
            stage: Stage::None,
            forced: false,
            paused: false,
            display_on: true,
            visible: false,
            alpha: 0,
            fade: None,
            baseline: 0,
            grace_until: 0,
            skip_logged: false,
            size: screen_size(),
            cursor_hidden: false,
            preview: false,
            tray_added: false,
            tb: taskbar::Taskbar::new(),
            dk: icons::Icons::new(),
            z_blocker: null_mut(),
            power_notify: 0,
            fg_hook: null_mut(),
            closing: false,
            on_battery: false,
            minute: 0,
            anchor: 0,
            raw_on: false,
            raw_failed: false,
            raw_seen: false,
            raw_button: false,
            raw_dist: 0,
            raw_last_move: 0,
            raw_time: 0,
            last_sound_ms: 0,
            multi: false,
            ov: Rect {
                l: 0,
                t: 0,
                r: 0,
                b: 0,
            },
            ov_region: Vec::new(),
            blanked: Vec::new(),
            all_blanked: true,
            ov_blank: Vec::new(),
            corner: CornerHold::default(),
            locked: false,
            lock_tick: 0,
        }
    }
}

/// Одноразовый сброс рабочего набора: после старта и после закрытия окна настроек.
fn trim_memory(st: &State) {
    unsafe {
        KillTimer(st.hwnd, T_TRIM);
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

fn log(st: &State, msg: &str) {
    if !st.cfg.log {
        return;
    }
    let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(side_file("OledOff.log"))
    else {
        return;
    };
    let t = unsafe {
        let mut t = zeroed();
        GetLocalTime(&mut t);
        t
    };
    let _ = writeln!(
        f,
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, msg
    );
}

fn last_input_tick() -> u32 {
    unsafe {
        let mut li = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut li) == 0 {
            return GetTickCount();
        }
        li.dwTime
    }
}

fn idle_ms() -> u64 {
    // сначала момент ввода, потом текущее время: иначе ввод между вызовами дал бы «минус» простоя
    let last = last_input_tick();
    idle_between(unsafe { GetTickCount() }, last)
}

fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

// ---------- оверлей ----------

fn apply_alpha(st: &mut State, a: u8) {
    st.alpha = a;
    unsafe {
        if a == 0 {
            if st.visible {
                ShowWindow(st.hwnd, SW_HIDE);
                st.visible = false;
            }
            return;
        }
        SetLayeredWindowAttributes(st.hwnd, 0, a, LWA_ALPHA);
        if !st.visible {
            let r = st.ov;
            SetWindowPos(
                st.hwnd,
                HWND_TOPMOST,
                r.l,
                r.t,
                r.r - r.l,
                r.b - r.t,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            st.visible = true;
        }
    }
}

fn start_fade(st: &mut State, to: u8, dur: u32) {
    unsafe {
        if dur == 0 || st.alpha == to {
            st.fade = None;
            KillTimer(st.hwnd, T_FADE);
            apply_alpha(st, to);
            settle(st);
            return;
        }
        st.fade = Some(Fade {
            from: st.alpha,
            to,
            start: now_ms(),
            dur,
        });
        SetTimer(st.hwnd, T_FADE, 16, None);
    }
}

fn fade_tick(st: &mut State) {
    let Some(f) = &st.fade else {
        unsafe { KillTimer(st.hwnd, T_FADE) };
        return;
    };
    let el = now_ms().saturating_sub(f.start);
    let a = fade_alpha(f.from, f.to, el, f.dur);
    let done = el >= f.dur as u64;
    apply_alpha(st, a);
    if done {
        st.fade = None;
        unsafe { KillTimer(st.hwnd, T_FADE) };
        settle(st);
    }
}

/// Переход закончен: на чистом чёрном курсор тоже гасим; при lock_on_black - блокировка из очереди.
fn settle(st: &mut State) {
    if st.stage == Stage::Black && st.alpha == 255 && !st.cursor_hidden {
        hide_cursor(st);
    }
    if lock_due(
        st.cfg.lock_on_black,
        st.stage,
        st.alpha,
        st.locked,
        st.forced,
        st.all_blanked,
    ) {
        st.locked = true;
        st.lock_tick = last_input_tick();
        unsafe { PostMessageW(st.hwnd, WM_LOCK, 0, 0) };
    }
}

fn hide_cursor(st: &mut State) {
    unsafe {
        let ex = GetWindowLongPtrW(st.hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(st.hwnd, GWL_EXSTYLE, ex & !(WS_EX_TRANSPARENT as isize));
        CURSOR_HIDDEN.store(true, Ordering::Relaxed);
        st.cursor_hidden = true;
        // курсор исчезает и без движения мыши; на негасимом мониторе его не трогаем
        let mut pt: POINT = zeroed();
        if GetCursorPos(&mut pt) != 0 && on_blanked(st, pt.x, pt.y) {
            SetCursorPos(pt.x, pt.y);
        }
    }
    st.baseline = last_input_tick();
    st.grace_until = st.grace_until.max(now_ms() + 100);
}

/// Вернуть прозрачность для кликов; вызывать ДО начала возврата яркости.
fn restore_cursor(st: &mut State) {
    if !st.cursor_hidden {
        return;
    }
    unsafe {
        let ex = GetWindowLongPtrW(st.hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(st.hwnd, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT as isize);
    }
    CURSOR_HIDDEN.store(false, Ordering::Relaxed);
    st.cursor_hidden = false;
}

fn enter_stage(st: &mut State, new: Stage) {
    let old = st.stage;
    st.preview = false;
    let text = match (old, new) {
        (Stage::None, Stage::Dim) => "idle→dim",
        (Stage::None, Stage::Black) if st.forced => "manual→black",
        (Stage::None, Stage::Black) => "idle→black",
        (Stage::Dim, Stage::Black) => "dim→black",
        _ => "stage",
    };
    log(st, text);
    if old == Stage::None {
        st.z_blocker = null_mut();
        st.baseline = last_input_tick();
        st.anchor = st.baseline;
        unsafe { SetTimer(st.hwnd, T_POLL, 50, None) };
    }
    st.stage = new;
    raw_sync(st);
    let to = target_alpha(times(st), new);
    let dur = st.cfg.fade_ms;
    start_fade(st, to, dur);
}

fn wake(st: &mut State) {
    log(st, "wake");
    st.forced = false;
    st.stage = Stage::None;
    st.grace_until = 0;
    unsafe {
        KillTimer(st.hwnd, T_POLL);
        // вернулись к экрану блокировки за секунду - монитор не выключать
        KillTimer(st.hwnd, T_MONOFF);
    }
    raw_sync(st);
    restore_cursor(st);
    start_fade(st, 0, WAKE_FADE_MS);
}

fn remove_now(st: &mut State) {
    st.preview = false;
    st.forced = false;
    st.stage = Stage::None;
    st.grace_until = 0;
    st.fade = None;
    raw_sync(st);
    restore_cursor(st);
    unsafe {
        KillTimer(st.hwnd, T_FADE);
        KillTimer(st.hwnd, T_POLL);
        KillTimer(st.hwnd, T_MONOFF);
    }
    apply_alpha(st, 0);
}

/// Raw Input мыши (не хук): нужен только при mouse_guard, пока экран затемнён или погашен.
/// При mouse_guard=0 ни одного вызова.
fn raw_sync(st: &mut State) {
    if st.stage == Stage::None {
        st.raw_failed = false;
    }
    let want = st.cfg.mouse_guard
        && st.stage != Stage::None
        && st.display_on
        && !st.closing
        && !st.raw_failed;
    if want == st.raw_on {
        return;
    }
    let rid = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: if want { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if want { st.hwnd } else { null_mut() },
    };
    let ok = unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } != 0;
    if want && !ok {
        st.raw_failed = true;
        log(st, "mouse guard: raw input register failed");
        return;
    }
    st.raw_on = want;
    st.raw_seen = false;
    st.raw_button = false;
    st.raw_dist = 0;
    st.raw_last_move = 0;
}

/// Событие мыши из WM_INPUT: накопить путь, отметить кнопку или колесо.
fn raw_mouse(st: &mut State, m: &RAWMOUSE, now: u64, time: u32) {
    if !st.raw_on {
        return;
    }
    st.raw_seen = true;
    st.raw_time = time;
    let buttons = unsafe { m.Anonymous.Anonymous.usButtonFlags };
    // абсолютные координаты (удалённый стол, планшет): путь не посчитать - как кнопка
    if buttons != 0 || m.usFlags & MOUSE_MOVE_ABSOLUTE != 0 {
        st.raw_button = true;
    }
    let d = m
        .lLastX
        .unsigned_abs()
        .saturating_add(m.lLastY.unsigned_abs());
    if d > 0 {
        st.raw_dist = guard_add(st.raw_dist, st.raw_last_move, now, d);
        st.raw_last_move = now;
    }
}

/// Окно настроек двигает «Насколько темнить»: показать уровень на всём экране на ~600 мс.
fn preview_level(st: &mut State) {
    if !st.display_on || st.stage != Stage::None {
        return;
    }
    st.preview = true;
    let a = target_alpha(&st.cfg, Stage::Dim);
    start_fade(st, a, 80);
    unsafe { SetTimer(st.hwnd, T_PREV, 600, None) };
}

fn preview_end(st: &mut State) {
    unsafe { KillTimer(st.hwnd, T_PREV) };
    if st.preview && st.stage == Stage::None {
        start_fade(st, 0, 400);
    }
    st.preview = false;
}

fn blackout_now(st: &mut State) {
    blackout(st, MANUAL_GRACE_MS);
}

fn blackout(st: &mut State, grace_ms: u64) {
    if st.paused || !st.display_on {
        return;
    }
    st.forced = true;
    st.grace_until = now_ms() + grace_ms;
    if st.stage != Stage::Black {
        enter_stage(st, Stage::Black);
    }
}

/// Пересчёт геометрии (старт, WM_DISPLAYCHANGE, смена blank_screens).
fn resize(st: &mut State) {
    layout(st);
    if st.visible {
        let r = st.ov;
        unsafe {
            SetWindowPos(
                st.hwnd,
                HWND_TOPMOST,
                r.l,
                r.t,
                r.r - r.l,
                r.b - r.t,
                SWP_NOACTIVATE,
            );
        }
    }
}

unsafe extern "system" fn monitor_cb(hm: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
    let v = &mut *(lp as *mut Vec<Monitor>);
    let mut mi: MONITORINFOEXW = zeroed();
    mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hm, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) != 0 {
        let n = mi
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(mi.szDevice.len());
        let dev = String::from_utf16_lossy(&mi.szDevice[..n]);
        v.push(Monitor {
            name: screen_name(&dev).to_string(),
            rect: rect_of(&mi.monitorInfo.rcMonitor),
            primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    1
}

fn monitors() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(monitor_cb),
            &mut v as *mut Vec<Monitor> as LPARAM,
        )
    };
    v
}

fn rect_of(r: &RECT) -> Rect {
    Rect {
        l: r.left,
        t: r.top,
        r: r.right,
        b: r.bottom,
    }
}

/// Экраны для окна настроек: основной первым, затем слева направо.
fn screens() -> Vec<ScreenInfo> {
    screen_list(&monitors())
}

/// Точка на гасимом мониторе.
fn on_blanked(st: &State, x: i32, y: i32) -> bool {
    if st.blanked.is_empty() {
        x >= 0 && y >= 0 && x < st.size.0 && y < st.size.1
    } else {
        st.blanked.iter().any(|r| r.contains(x, y))
    }
}

/// Монитор `m` гасится.
fn is_blanked(st: &State, m: Rect) -> bool {
    if st.blanked.is_empty() {
        (m.l, m.t, m.r, m.b) == (0, 0, st.size.0, st.size.1)
    } else {
        st.blanked.contains(&m)
    }
}

/// Прямоугольник монитора под окном или точкой (один монитор - основной экран).
fn monitor_rect(st: &State, hm: HMONITOR) -> Option<Rect> {
    if !st.multi {
        return Some(Rect {
            l: 0,
            t: 0,
            r: st.size.0,
            b: st.size.1,
        });
    }
    unsafe {
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(hm, &mut mi) != 0).then(|| rect_of(&mi.rcMonitor))
    }
}

/// Пустой blank_screens или один монитор: основной экран (0,0,ширина,высота), как в 0.7.1,
/// без перечисления мониторов. Иначе - объединение гасимых мониторов и регион из них;
/// регион принадлежит окну после SetWindowRgn.
fn layout(st: &mut State) {
    st.size = screen_size();
    st.multi = unsafe { GetSystemMetrics(SM_CMONITORS) } > 1;
    let had_region = !st.ov_region.is_empty();
    let l = if st.multi && !st.cfg.blank_screens.is_empty() {
        Some(overlay_layout(&monitors(), &st.cfg.blank_screens))
    } else {
        None
    };
    if let Some(l) = l {
        st.ov = l.bounds;
        st.ov_region = l.region.unwrap_or_default();
        st.blanked = l.blanked;
        st.all_blanked = l.all;
        st.ov_blank = st.cfg.blank_screens.clone();
    } else {
        st.ov = Rect {
            l: 0,
            t: 0,
            r: st.size.0,
            b: st.size.1,
        };
        st.ov_region = Vec::new();
        st.blanked = Vec::new();
        st.all_blanked = !st.multi;
        st.ov_blank = Vec::new();
    }
    if st.hwnd.is_null() || (!had_region && st.ov_region.is_empty()) {
        return;
    }
    unsafe {
        if st.ov_region.is_empty() {
            SetWindowRgn(st.hwnd, null_mut(), st.visible as BOOL);
            return;
        }
        let rgn = CreateRectRgn(0, 0, 0, 0);
        for r in &st.ov_region {
            let part = CreateRectRgn(r.l, r.t, r.r, r.b);
            CombineRgn(rgn, rgn, part, RGN_OR);
            DeleteObject(part);
        }
        if SetWindowRgn(st.hwnd, rgn, st.visible as BOOL) == 0 {
            DeleteObject(rgn);
        }
    }
}

// ---------- исключения ----------

fn display_required() -> bool {
    unsafe {
        let mut state: u32 = 0;
        let r = CallNtPowerInformation(
            SystemExecutionState,
            null(),
            0,
            &mut state as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        );
        r == 0 && state & ES_DISPLAY_REQUIRED != 0
    }
}

fn window_class(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn window_exe(h: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(p);
        if ok == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Some(full.rsplit('\\').next().unwrap_or(&full).to_string())
    }
}

/// Прямоугольник окна-кандидата в полноэкранные: видимое, не свёрнутое, не рабочий стол и не панель.
fn fullscreen_candidate(fg: HWND) -> Option<RECT> {
    unsafe {
        if IsWindowVisible(fg) == 0 || IsIconic(fg) != 0 {
            return None;
        }
        if matches!(
            window_class(fg).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd"
        ) {
            return None;
        }
        // развёрнутое обычное окно с заголовком (при автоскрытой панели задач
        // оно тоже покрывает весь экран) — не полноэкранный режим
        if IsZoomed(fg) != 0 && GetWindowLongW(fg, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION {
            return None;
        }
        let mut r: RECT = zeroed();
        if GetWindowRect(fg, &mut r) == 0 {
            return None;
        }
        Some(r)
    }
}

fn covers(r: &RECT, m: Rect) -> bool {
    r.left <= m.l && r.top <= m.t && r.right >= m.r && r.bottom >= m.b
}

/// Окно покрывает основной монитор (слой панели задач).
fn is_fullscreen(st: &State, fg: HWND) -> bool {
    fullscreen_candidate(fg)
        .is_some_and(|r| r.left <= 0 && r.top <= 0 && r.right >= st.size.0 && r.bottom >= st.size.1)
}

/// Окно покрывает свой монитор, и этот монитор гасится (исключение «не гасить», угол экрана).
fn is_fullscreen_own(st: &State, fg: HWND) -> bool {
    if !st.multi {
        return is_fullscreen(st, fg);
    }
    let Some(r) = fullscreen_candidate(fg) else {
        return false;
    };
    let hm = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST) };
    monitor_rect(st, hm).is_some_and(|m| covers(&r, m) && is_blanked(st, m))
}

/// Причина, по которой затемнение не начинается (для лога), либо None.
fn exclusion(st: &State) -> Option<String> {
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_null() && fg != st.hwnd {
        if !st.cfg.exclude_processes.is_empty() {
            if let Some(exe) = window_exe(fg) {
                if process_excluded(&st.cfg.exclude_processes, &exe) {
                    return Some(format!("process {exe}"));
                }
            }
        }
        if st.cfg.exclude_fullscreen && is_fullscreen_own(st, fg) {
            return Some("fullscreen".into());
        }
    }
    if st.cfg.respect_display_requests && display_required() {
        return Some("display-required".into());
    }
    if st.cfg.sound_keeps_on && sound_recent(now_ms(), st.last_sound_ms, SOUND_HOLD_MS) {
        return Some("sound".into());
    }
    None
}

// ---------- таймеры ----------

/// Действующие времена: батарея и ночь из значений, прочитанных на T_IDLE.
fn times(st: &State) -> Times {
    effective(&st.cfg, st.on_battery, st.minute)
}

/// Батарея и время суток - только при включённых функциях (раз в секунду, T_IDLE).
fn refresh_clock(st: &mut State) {
    unsafe {
        if st.cfg.battery_times {
            let mut ps: SYSTEM_POWER_STATUS = zeroed();
            st.on_battery = GetSystemPowerStatus(&mut ps) != 0 && ps.ACLineStatus == 0;
        }
        if st.cfg.night {
            let mut t = zeroed();
            GetLocalTime(&mut t);
            st.minute = t.wHour as u32 * 60 + t.wMinute as u32;
        }
    }
}

fn evaluate(st: &mut State) {
    let t = times(st);
    // mouse_guard: проигнорированные толчки мыши двигают тик ввода, простой - от последнего настоящего
    let idle = if st.raw_on {
        idle_between(unsafe { GetTickCount() }, st.anchor)
    } else {
        idle_ms()
    };
    if idle < first_threshold_ms(t) {
        st.skip_logged = false;
    }
    if st.locked && last_input_tick() != st.lock_tick {
        st.locked = false;
    }
    let ctx = Ctx {
        idle_ms: idle,
        paused: st.paused,
        forced: st.forced,
        excluded: false,
        current: st.stage,
    };
    let mut target = pick_stage(t, &ctx);
    if target < st.stage {
        let new_input = !st.raw_on && last_input_tick() != st.anchor;
        target = hold_stage(st.stage, target, st.paused, new_input);
    }
    if st.stage == Stage::None && target != Stage::None {
        if let Some(reason) = exclusion(st) {
            target = Stage::None;
            if !st.skip_logged {
                st.skip_logged = true;
                log(st, &format!("skip: {reason}"));
            }
        }
    }
    if target == st.stage {
        return;
    }
    if target == Stage::None {
        wake(st);
    } else {
        enter_stage(st, target);
    }
}

/// Окно закрывает часть гасимого монитора (не меньше 16x16 px).
fn covers_blanked(st: &State, r: &RECT) -> bool {
    let part = |m: &Rect| {
        covers_screen(
            r.left - m.l,
            r.top - m.t,
            r.right - m.l,
            r.bottom - m.t,
            m.r - m.l,
            m.b - m.t,
        )
    };
    if st.blanked.is_empty() {
        part(&st.ov)
    } else {
        st.blanked.iter().any(part)
    }
}

/// Видимое чужое окно выше оверлея, закрывающее часть экрана (окна своего процесса не в счёт).
fn window_above(st: &State) -> HWND {
    unsafe {
        let own = GetCurrentProcessId();
        let mut h = GetWindow(st.hwnd, GW_HWNDPREV);
        while !h.is_null() {
            let mut cloaked: i32 = 0;
            let mut r: RECT = zeroed();
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, &mut pid);
            if pid != own
                && IsWindowVisible(h) != 0
                && !(DwmGetWindowAttribute(h, 14, &mut cloaked as *mut i32 as *mut _, 4) == 0
                    && cloaked != 0)
                && GetWindowRect(h, &mut r) != 0
                && covers_blanked(st, &r)
            {
                return h;
            }
            h = GetWindow(h, GW_HWNDPREV);
        }
        null_mut()
    }
}

/// Чёрный оверлей - верхний в topmost-зоне: поднять, только если над ним оказалось другое окно
/// (панель задач после активации, экранное сообщение). Окно, которое осталось выше и после
/// подъёма (оно в зоне выше нашей), второй раз не поднимаем.
fn ensure_top(st: &mut State) {
    let h = window_above(st);
    if h.is_null() || h == st.z_blocker {
        st.z_blocker = h;
        return;
    }
    st.z_blocker = h;
    log(st, &format!("raise over {}", window_class(h)));
    unsafe {
        SetWindowPos(
            st.hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn poll(st: &mut State) {
    if st.stage == Stage::Black && st.visible {
        ensure_top(st);
    }
    raw_sync(st);
    if st.grace_until != 0 {
        // отпускание клавиш после команды не считается вводом
        st.baseline = last_input_tick();
        if now_ms() >= st.grace_until {
            st.grace_until = 0;
        }
        st.raw_seen = false;
        st.raw_button = false;
        st.raw_dist = 0;
        return;
    }
    let tick = last_input_tick();
    if tick != st.baseline {
        let px = st.cfg.mouse_guard_px;
        // последний ввод заметно позже последнего события мыши - клавиатура или касание
        let mouse = st.raw_seen && !input_after_mouse(tick, st.raw_time);
        if st.raw_on && mouse_nudge(true, mouse, st.raw_button, st.raw_dist, px) == Nudge::Ignore {
            st.baseline = tick;
        } else {
            wake(st);
            return;
        }
    }
    st.raw_seen = false;
    st.raw_button = false;
    evaluate(st);
}

// ---------- питание ----------

fn power_off(st: &mut State, text: &str) {
    if !st.display_on {
        return;
    }
    log(st, text);
    st.display_on = false;
    taskbar::sync(st);
    raw_sync(st);
    unsafe {
        KillTimer(st.hwnd, T_IDLE);
        KillTimer(st.hwnd, T_POLL);
        KillTimer(st.hwnd, T_FADE);
        KillTimer(st.hwnd, T_PREV);
        KillTimer(st.hwnd, T_MONOFF);
    }
    // показ уровня из окна настроек иначе запустил бы угасание по T_PREV при выключенном мониторе
    if st.preview {
        st.preview = false;
        st.fade = None;
        apply_alpha(st, 0);
    }
    if let Some(f) = st.fade.take() {
        apply_alpha(st, f.to);
        settle(st);
    }
}

fn power_on(st: &mut State, text: &str) {
    if st.display_on {
        return;
    }
    log(st, text);
    st.display_on = true;
    unsafe { SetTimer(st.hwnd, T_IDLE, 1000, None) };
    taskbar::sync(st);
    if st.stage == Stage::None {
        return;
    }
    // mouse_guard: простой считается от якоря - ввод, пока монитор был выключен, иначе не разбудит
    if idle_ms() < RECENT_INPUT_MS || (st.cfg.mouse_guard && last_input_tick() != st.baseline) {
        wake(st);
    } else {
        st.baseline = last_input_tick();
        unsafe { SetTimer(st.hwnd, T_POLL, 50, None) };
        raw_sync(st);
    }
}

/// Угол экрана «погасить сейчас» на общем тике 150 мс. Пауза, выключенный монитор, уже
/// идущее гашение и зажатая кнопка мыши (перетаскивание) расходуют удержание до выхода из угла.
fn corner_tick(st: &mut State) {
    let c = st.cfg.corner;
    if c == Corner::None {
        return;
    }
    let now = now_ms();
    let hold = corner_wait_ms(st.cfg.corner_hold_ms);
    if st.paused || !st.display_on || st.stage != Stage::None || st.closing {
        st.corner.step(true, true, now, hold);
        return;
    }
    let mut pt: POINT = unsafe { zeroed() };
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return;
    }
    // один монитор: один GetCursorPos на тик, остальное - только в углу
    let hm = if st.multi {
        unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) }
    } else {
        null_mut()
    };
    let at = monitor_rect(st, hm).is_some_and(|m| in_corner(c, pt.x, pt.y, m));
    let held = at
        && unsafe {
            (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RBUTTON as i32) as u16 & 0x8000) != 0
        };
    if !st.corner.step(at, held, now, hold) {
        return;
    }
    // игра или полноэкранная программа: угол не срабатывает
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_null() && fg != st.hwnd {
        if is_fullscreen_own(st, fg) {
            return;
        }
        if !st.cfg.exclude_processes.is_empty()
            && window_exe(fg).is_some_and(|e| process_excluded(&st.cfg.exclude_processes, &e))
        {
            return;
        }
    }
    log(st, "corner");
    blackout(st, CORNER_GRACE_MS);
}

/// lock_on_black: заблокировать Windows; оверлей остаётся чёрным, монитор выключается по T_MONOFF.
/// Из очереди (WM_LOCK), вызовы наружу - не под займом State.
fn lock_and_sleep_display(hwnd: HWND) {
    let Some(go) = try_with(|st| {
        let go = st.locked && st.stage == Stage::Black && st.alpha == 255 && !st.closing;
        if !go {
            st.locked = false;
        }
        go
    }) else {
        unsafe { PostMessageW(hwnd, WM_LOCK, 0, 0) };
        return;
    };
    if !go {
        return;
    }
    let ok = unsafe { LockWorkStation() } != 0;
    // удалось - оверлей остаётся чёрным (без вспышки стола), монитор гаснет через секунду;
    // нет - оверлей чёрный, как без настройки, повтор после нового ввода
    if ok {
        unsafe { SetTimer(hwnd, T_MONOFF, 1000, None) };
    }
    try_with(|st| log(st, if ok { "lock" } else { "lock: failed" }));
}

/// Выключить монитор после блокировки: обработает DefWindowProc, не под займом State.
fn monitor_off(hwnd: HWND) {
    unsafe {
        KillTimer(hwnd, T_MONOFF);
        PostMessageW(hwnd, WM_SYSCOMMAND, SC_MONITORPOWER as usize, 2);
    }
}

/// T_IDLE: звук опрашивается до займа State (вызовы в службу звука), затем батарея, ночь, ступени.
fn idle_tick() {
    let (sound, listen) = with(|st| {
        (
            st.cfg.sound_keeps_on,
            st.display_on && !st.paused && st.stage == Stage::None && !st.closing,
        )
    });
    let heard = if sound {
        listen && audio::poll(now_ms())
    } else {
        audio::release_all();
        false
    };
    with(|st| {
        if heard {
            st.last_sound_ms = now_ms();
        }
        refresh_clock(st);
        if st.multi && st.cfg.blank_screens != st.ov_blank {
            resize(st);
        }
        evaluate(st);
    });
}

fn power_event(wp: usize, lp: isize) -> Option<PowerEvent> {
    match wp as u32 {
        PBT_POWERSETTINGCHANGE => unsafe {
            let ps = lp as *const POWERBROADCAST_SETTING;
            if ps.is_null()
                || !same_guid(&(*ps).PowerSetting, &GUID_CONSOLE_DISPLAY_STATE)
                || (*ps).DataLength < 4
            {
                return None;
            }
            let v = std::ptr::read_unaligned((*ps).Data.as_ptr() as *const u32);
            Some(PowerEvent::Display(v))
        },
        PBT_APMSUSPEND => Some(PowerEvent::Suspend),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => Some(PowerEvent::Resume),
        _ => None,
    }
}

/// Подписка на состояние монитора; новая подписка сразу присылает текущее значение.
fn subscribe_display(hwnd: HWND) -> HPOWERNOTIFY {
    unsafe {
        RegisterPowerSettingNotification(
            hwnd,
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
    }
}

/// Событие питания с поколением `seq`. Пришло, пока State занят, - отложить через очередь;
/// отложенное применяется, только если после него не приходило более новое событие.
fn on_power(hwnd: HWND, ev: PowerEvent, seq: u32) {
    let late = || unsafe {
        PostMessageW(hwnd, WM_POWER_LATE, ev.code(), seq as isize);
    };
    let Some(on) = display_after(ev) else {
        // после сна не предполагаем, что монитор включён: переподписка пришлёт его состояние
        let Some(old) = try_with(|st| {
            if st.closing {
                return None;
            }
            log(st, "resume");
            Some(std::mem::replace(&mut st.power_notify, 0))
        }) else {
            late();
            return;
        };
        let Some(old) = old else { return };
        unsafe {
            if old != 0 {
                UnregisterPowerSettingNotification(old);
            }
        }
        let pn = subscribe_display(hwnd);
        with(|st| {
            st.power_notify = pn;
            // подписка не удалась - состояние не придёт: считать монитор включённым
            if pn == 0 {
                power_on(st, "resume: display state unknown")
            }
        });
        return;
    };
    let text = match ev {
        PowerEvent::Suspend => "suspend",
        _ if on => "display on",
        _ => "display off",
    };
    let done = try_with(|st| {
        if st.closing {
        } else if on {
            power_on(st, text)
        } else {
            power_off(st, text)
        }
    });
    if done.is_none() {
        late();
    }
}

// ---------- трей, меню, автозапуск ----------

fn make_icon() -> HICON {
    const N: i32 = 32;
    let mut px = vec![0u32; (N * N) as usize];
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
            let d = (dx * dx + dy * dy).sqrt();
            px[(y * N + x) as usize] = if d < 11.0 {
                0xFF10_1010
            } else if d <= 15.0 {
                0xFFE8_E8E8
            } else {
                0
            };
        }
    }
    let mask = [0u8; (N * N / 8) as usize];
    unsafe {
        let color = CreateBitmap(N, N, 1, 32, px.as_ptr() as *const _);
        let m = CreateBitmap(N, N, 1, 1, mask.as_ptr() as *const _);
        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: m,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(color);
        DeleteObject(m);
        icon
    }
}

fn tray(st: &State, msg: u32) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = st.hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = st.icon;
        let tip = w(if st.paused {
            tr(lang_of(&st.cfg), S::TipPaused)
        } else {
            "OledOff"
        });
        let n = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..n].copy_from_slice(&tip[..n]);
        Shell_NotifyIconW(msg, &nid);
    }
}

/// Значок в трее по настройке `tray_icon`: добавить или убрать, если состояние отличается.
fn tray_sync(st: &mut State) {
    if st.cfg.tray_icon != st.tray_added {
        tray(
            st,
            if st.cfg.tray_icon {
                NIM_ADD
            } else {
                NIM_DELETE
            },
        );
        st.tray_added = st.cfg.tray_icon;
    }
}

/// Первый раз запускает schtasks (вызывать вне `with`), дальше - запомненное.
fn autostart_enabled() -> bool {
    autostart::enabled(instance())
}

/// Переименование OledLite -> OledOff: старое значение автозапуска заменить новым
/// (тем же способом, через Run: schtasks при старте не вызывается).
fn migrate_autostart() {
    unsafe {
        let old = w("OledLite");
        let had = RegGetValueW(
            HKEY_CURRENT_USER,
            w(RUN_KEY).as_ptr(),
            old.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        ) == 0;
        if had {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, w(RUN_KEY).as_ptr(), old.as_ptr());
            let exe = exe_path().display().to_string();
            autostart::set_run(instance(), Some(&autostart::run_value(&exe, instance())));
        }
    }
}

fn set_autostart(on: bool) {
    autostart::set(instance(), on);
}

fn toggle_pause(st: &mut State) {
    st.paused = !st.paused;
    log(st, if st.paused { "pause on" } else { "pause off" });
    if st.paused {
        remove_now(st);
    }
    taskbar::sync(st);
    if st.tray_added {
        tray(st, NIM_MODIFY);
    }
}

/// Выход и конец сеанса: снять подписки, убрать значок и оверлей, вернуть прозрачность для мыши,
/// вид панели, полоску и значки стола. Повторный вызов ничего не делает.
fn shutdown(st: &mut State) {
    st.closing = true;
    unsafe {
        if !st.fg_hook.is_null() {
            UnhookWinEvent(st.fg_hook);
            st.fg_hook = null_mut();
        }
        if st.power_notify != 0 {
            UnregisterPowerSettingNotification(st.power_notify);
            st.power_notify = 0;
        }
    }
    if st.tray_added {
        tray(st, NIM_DELETE);
        st.tray_added = false;
    }
    remove_now(st);
    taskbar::destroy(st);
    unsafe {
        KillTimer(st.hwnd, T_IDLE);
        KillTimer(st.hwnd, T_PREV);
        KillTimer(st.hwnd, T_TRIM);
        KillTimer(st.hwnd, T_MONOFF);
        UnregisterHotKey(st.hwnd, HOTKEY_ID);
    }
}

fn register_hotkey(st: &State) -> bool {
    unsafe {
        UnregisterHotKey(st.hwnd, HOTKEY_ID);
        let Some(h) = st.cfg.hotkey else { return true };
        if RegisterHotKey(st.hwnd, HOTKEY_ID, h.mods | MOD_NOREPEAT, h.vk) == 0 {
            log(st, "hotkey: register failed");
            return false;
        }
        true
    }
}

fn save_settings(cfg: &Settings) {
    if SHOTS.load(Ordering::Relaxed) {
        return;
    }
    let _ = std::fs::write(side_file("OledOff.ini"), to_ini(cfg));
}

fn show_menu(hwnd: HWND) {
    let (paused, lang) = with(|st| (st.paused, lang_of(&st.cfg)));
    let auto = autostart_enabled();
    unsafe {
        let m = CreatePopupMenu();
        if m.is_null() {
            return;
        }
        let chk = |c: bool| MF_STRING | if c { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(
            m,
            MF_STRING,
            CMD_NOW as usize,
            w(tr(lang, S::BlackNow)).as_ptr(),
        );
        AppendMenuW(
            m,
            chk(paused),
            CMD_PAUSE as usize,
            w(tr(lang, S::Pause)).as_ptr(),
        );
        AppendMenuW(
            m,
            chk(auto),
            CMD_AUTOSTART as usize,
            w(tr(lang, S::Autostart)).as_ptr(),
        );
        AppendMenuW(
            m,
            MF_STRING,
            CMD_SETTINGS as usize,
            w(tr(lang, S::MenuSettings)).as_ptr(),
        );
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(
            m,
            MF_STRING,
            CMD_EXIT as usize,
            w(tr(lang, S::MenuExit)).as_ptr(),
        );
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            m,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(m);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match cmd as u32 {
            CMD_NOW => with(blackout_now),
            CMD_PAUSE => with(toggle_pause),
            CMD_AUTOSTART => set_autostart(!auto),
            CMD_SETTINGS => settings_ui::open(),
            CMD_EXIT => {
                // явный выход: разблокировка и сон не возвращают программу до конца сеанса
                autostart::mark_exit(instance());
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

// ---------- окно ----------

/// Смена активного окна (не хук ввода: WINEVENT_OUTOFCONTEXT, вызывается в нашем потоке из очереди).
unsafe extern "system" fn on_foreground(
    _: HWINEVENTHOOK,
    _: u32,
    fg: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    foreground_event(fg);
}

/// Смена активного окна; State занят - отложить через очередь, не терять.
fn foreground_event(fg: HWND) {
    if try_with(|st| taskbar::foreground(st, fg)).is_none() {
        unsafe {
            PostMessageW(
                OVERLAY.load(Ordering::Relaxed) as HWND,
                WM_FG_LATE,
                fg as usize,
                0,
            )
        };
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wp == T_IDLE => {
            idle_tick();
            0
        }
        WM_TIMER if wp == T_MONOFF => {
            monitor_off(hwnd);
            0
        }
        WM_TIMER => {
            with(|st| match wp {
                T_POLL => poll(st),
                T_FADE => fade_tick(st),
                T_TB => {
                    if tb_work_needed(&st.cfg, st.display_on, st.paused) {
                        taskbar::tick(st);
                    }
                    corner_tick(st);
                }
                T_TBFADE => taskbar::fade_tick(st),
                T_PREV => preview_end(st),
                T_TRIM => trim_memory(st),
                T_TBFAST => taskbar::burst_tick(st),
                _ => {}
            });
            0
        }
        WM_OPEN_SETTINGS => {
            settings_ui::open();
            0
        }
        WM_HOTKEY => {
            with(blackout_now);
            0
        }
        WM_DISPLAYCHANGE => {
            if try_with(resize).is_none() {
                PostMessageW(hwnd, msg, wp, lp);
            }
            0
        }
        WM_POWERBROADCAST => {
            if let Some(ev) = power_event(wp, lp) {
                let seq = POWER_SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
                on_power(hwnd, ev, seq);
            }
            1
        }
        WM_POWER_LATE => {
            // после откладывания пришло более новое событие питания - это устарело
            if lp as u32 == POWER_SEQ.load(Ordering::Relaxed) {
                on_power(hwnd, PowerEvent::from_code(wp), lp as u32);
            }
            0
        }
        WM_FG_LATE => {
            foreground_event(wp as HWND);
            0
        }
        WM_LOCK => {
            lock_and_sleep_display(hwnd);
            0
        }
        WM_INPUT => {
            // только мышь, только при mouse_guard в стадии != None (иначе не зарегистрировано)
            let mut ri: RAWINPUT = zeroed();
            let mut size = size_of::<RAWINPUT>() as u32;
            let n = GetRawInputData(
                lp as HRAWINPUT,
                RID_INPUT,
                &mut ri as *mut RAWINPUT as *mut _,
                &mut size,
                size_of::<RAWINPUTHEADER>() as u32,
            );
            if n != u32::MAX && ri.header.dwType == RIM_TYPEMOUSE {
                let m = ri.data.mouse;
                let now = now_ms();
                // занято - событие пропускается: смена тика без события мыши будит
                let time = GetMessageTime() as u32;
                try_with(|st| raw_mouse(st, &m, now, time));
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            // после возврата процесс могут завершить в любой момент: вернуть систему сейчас
            if wp != 0 {
                settings_ui::close();
                settings_ui::save_pending();
                try_with(shutdown);
                DestroyWindow(hwnd);
            }
            0
        }
        WM_TRAY => {
            // меню и окно настроек берут State: занят - повторить из очереди
            if try_with(|_| ()).is_none() {
                PostMessageW(hwnd, msg, wp, lp);
                return 0;
            }
            match lp as u32 {
                WM_RBUTTONUP => show_menu(hwnd),
                WM_LBUTTONUP => settings_ui::open(),
                _ => {}
            }
            0
        }
        WM_SETCURSOR if CURSOR_HIDDEN.load(Ordering::Relaxed) => {
            SetCursor(null_mut());
            1
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATEANDEAT as LRESULT,
        WM_DESTROY => {
            // «Выход», WM_CLOSE: вернуть систему, пока окно ещё живо (значок трея снимается по нему)
            settings_ui::close();
            try_with(shutdown);
            audio::release_all();
            PostQuitMessage(0);
            0
        }
        m if m != 0 && m == TASKBAR_MSG.load(Ordering::Relaxed) => {
            let done = try_with(|st| {
                if st.tray_added {
                    tray(st, NIM_ADD);
                }
            });
            if done.is_none() {
                PostMessageW(hwnd, msg, wp, lp);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn main() {
    let mut open = false;
    // автозапуск: уже работает - выйти молча, окно настроек не открывать
    let mut ensure = false;
    let mut shots = false;
    // отладка: отдельный мьютекс, чтобы тестовый экземпляр жил рядом с рабочим
    let mut instance = String::new();
    for a in std::env::args().skip(1) {
        if a == "--settings" || a.starts_with("--settings=") {
            open = true;
        } else if a == "--ensure" {
            ensure = true;
        } else if let Some(n) = a.strip_prefix("--instance=") {
            instance = n.to_string();
        } else if let Some(n) = a.strip_prefix("--dpi=") {
            let v: u32 = n.parse().unwrap_or(0);
            settings_ui::set_dpi_override(if v == 0 { 0 } else { v.clamp(48, 480) });
        } else if let Some(n) = a.strip_prefix("--section=") {
            settings_ui::set_section_override(n.parse().unwrap_or(255));
        } else if a == "--shots" {
            // отладка для снимков окна: только окно настроек, без горячей клавиши, панели, значков и таймера гашения
            shots = true;
            open = true;
            SHOTS.store(true, Ordering::Relaxed);
        }
    }
    if !ensure {
        autostart::clear_exit(&instance);
    } else if autostart::exit_marked(&instance) {
        return;
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mutex = CreateMutexW(
            null(),
            0,
            w(&format!(
                "Local\\OledOff.SingleInstance{instance}{}",
                if shots { ".Shots" } else { "" }
            ))
            .as_ptr(),
        );
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if ensure {
                return;
            }
            // повторный запуск (с аргументами или без) открывает окно настроек работающего
            let h = FindWindowW(
                w("OledOffOverlay").as_ptr(),
                w(&format!("OledOff{instance}")).as_ptr(),
            );
            if !h.is_null() {
                AllowSetForegroundWindow(u32::MAX);
                PostMessageW(h, WM_OPEN_SETTINGS, 0, 0);
            }
            return;
        }
        let _ = INSTANCE.set(instance.clone());
        if !shots {
            migrate_autostart();
        }
        TASKBAR_MSG.store(
            RegisterWindowMessageW(w("TaskbarCreated").as_ptr()),
            Ordering::Relaxed,
        );
        let hinst = GetModuleHandleW(null());
        let class = w("OledOffOverlay");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
            hIconSm: null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            return;
        }
        let tb_class = w("OledOffTaskbar");
        RegisterClassExW(&WNDCLASSEXW {
            lpfnWndProc: Some(DefWindowProcW),
            lpszClassName: tb_class.as_ptr(),
            ..wc
        });
        let set_class = w("OledOffSettings");
        RegisterClassExW(&WNDCLASSEXW {
            lpfnWndProc: Some(settings_ui::proc_),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: COLOR_BTNFACE_BRUSH as HBRUSH,
            lpszClassName: set_class.as_ptr(),
            ..wc
        });
        let size = with(|st| st.size);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            w(&format!("OledOff{instance}")).as_ptr(),
            WS_POPUP,
            0,
            0,
            size.0,
            size.1,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
        OVERLAY.store(hwnd as isize, Ordering::Relaxed);
        with(|st| {
            st.hwnd = hwnd;
            layout(st);
            st.icon = make_icon();
            if !shots {
                tray_sync(st);
                register_hotkey(st);
                SetTimer(hwnd, T_IDLE, 1000, None);
                SetTimer(hwnd, T_TRIM, 2000, None);
                taskbar::heal(st);
                taskbar::sync(st);
            }
        });
        if open {
            settings_ui::open();
        }
        if !shots {
            let pn = subscribe_display(hwnd);
            let fg_hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(on_foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            with(|st| {
                st.power_notify = pn;
                st.fg_hook = fg_hook;
            });
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // обычно уже сделано в WM_DESTROY; повтор безвреден
        settings_ui::save_pending();
        with(|st| {
            // снимки: панель, значки и хоткей не трогались, откатывать нечего
            if !shots {
                shutdown(st);
            }
            if !st.icon.is_null() {
                DestroyIcon(st.icon);
            }
        });
        audio::release_all();
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
    }
}

fn same_guid(a: &windows_sys::core::GUID, b: &windows_sys::core::GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}
