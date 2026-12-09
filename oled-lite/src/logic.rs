//! Чистая логика без Win32: ступени, кривая плавности, разбор ini и хоткея.

use crate::i18n::LangPref;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Stage {
    None,
    Dim,
    Black,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    /// Маски MOD_*: Alt=1, Ctrl=2, Shift=4, Win=8.
    pub mods: u32,
    pub vk: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub dim_after_s: u32,
    pub dim_level_pct: u32,
    pub black_after_s: u32,
    pub fade_ms: u32,
    pub exclude_fullscreen: bool,
    pub respect_display_requests: bool,
    pub exclude_processes: Vec<String>,
    pub hotkey: Option<Hotkey>,
    pub log: bool,
    pub taskbar_dim: bool,
    pub taskbar_level_pct: u32,
    pub tray_icon: bool,
    pub taskbar_look_windows: TbLook,
    pub taskbar_look_desktop: TbLook,
    pub taskbar_hide_peek: bool,
    pub desktop_icons_hide: bool,
    pub lang: LangPref,
    pub battery_times: bool,
    pub battery_dim_after_s: u32,
    pub battery_black_after_s: u32,
    pub night: bool,
    /// Начало и конец ночи - минуты от полуночи.
    pub night_from: u32,
    pub night_to: u32,
    pub night_dim_after_s: u32,
    pub night_black_after_s: u32,
    pub night_level_pct: u32,
    pub mouse_guard: bool,
    pub mouse_guard_px: u32,
    pub corner: Corner,
    pub corner_hold_ms: u32,
    pub sound_keeps_on: bool,
    /// Имена экранов, которые гасить (DISPLAY1, ...), в верхнем регистре; пусто - только основной.
    pub blank_screens: Vec<String>,
    pub lock_on_black: bool,
    /// Последняя команда красной точке из окна настроек; None - неизвестно.
    pub reddot_last: Option<DotState>,
}

/// Угол экрана для «погасить сейчас».
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corner {
    None,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Corner; 5] = [
        Corner::None,
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Corner::None => "none",
            Corner::TopLeft => "tl",
            Corner::TopRight => "tr",
            Corner::BottomLeft => "bl",
            Corner::BottomRight => "br",
        }
    }

    pub fn parse(v: &str) -> Option<Corner> {
        let v = v.trim().to_lowercase();
        Corner::ALL.into_iter().find(|c| c.name() == v)
    }
}

/// Команда красной точке (аргумент LedDot.exe); состояние самой точки прочитать нельзя.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DotState {
    Off,
    On,
    Blink,
}

impl DotState {
    pub const ALL: [DotState; 3] = [DotState::Off, DotState::On, DotState::Blink];

    pub fn name(self) -> &'static str {
        match self {
            DotState::Off => "off",
            DotState::On => "on",
            DotState::Blink => "blink",
        }
    }

    /// Также для записи `reddot_last` по аргументу LedDot.exe (off, on, blink).
    pub fn parse(v: &str) -> Option<DotState> {
        let v = v.trim().to_lowercase();
        DotState::ALL.into_iter().find(|d| d.name() == v)
    }
}

pub const DEFAULT_HOTKEY: Hotkey = Hotkey {
    mods: 2 | 1,
    vk: b'B' as u32,
};

impl Default for Settings {
    fn default() -> Self {
        Settings {
            dim_after_s: 45,
            dim_level_pct: 60,
            black_after_s: 60,
            fade_ms: 750,
            exclude_fullscreen: true,
            respect_display_requests: true,
            exclude_processes: Vec::new(),
            hotkey: Some(DEFAULT_HOTKEY),
            log: false,
            taskbar_dim: true,
            taskbar_level_pct: 50,
            tray_icon: true,
            taskbar_look_windows: TbLook::Black,
            taskbar_look_desktop: TbLook::Blur,
            taskbar_hide_peek: false,
            desktop_icons_hide: false,
            lang: LangPref::Auto,
            battery_times: false,
            battery_dim_after_s: 20,
            battery_black_after_s: 30,
            night: false,
            night_from: 23 * 60,
            night_to: 7 * 60,
            night_dim_after_s: 15,
            night_black_after_s: 25,
            night_level_pct: 85,
            mouse_guard: false,
            mouse_guard_px: 150,
            corner: Corner::None,
            corner_hold_ms: 500,
            sound_keeps_on: false,
            blank_screens: Vec::new(),
            lock_on_black: false,
            reddot_last: None,
        }
    }
}

pub struct Ctx {
    pub idle_ms: u64,
    pub paused: bool,
    /// Принудительное «погасить сейчас» ещё не снято вводом.
    pub forced: bool,
    pub excluded: bool,
    pub current: Stage,
}

/// Действующие времена простоя и уровень затемнения (база, батарея, ночь).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Times {
    pub dim_s: u32,
    pub black_s: u32,
    pub level_pct: u32,
}

impl From<&Settings> for Times {
    fn from(s: &Settings) -> Times {
        Times {
            dim_s: s.dim_after_s,
            black_s: s.black_after_s,
            level_pct: s.dim_level_pct,
        }
    }
}

/// Минута суток `m` внутри [from, to); интервал может переходить через полночь; from == to - ночи нет.
pub fn in_night(from: u32, to: u32, m: u32) -> bool {
    if from == to {
        false
    } else if from < to {
        m >= from && m < to
    } else {
        m >= from || m < to
    }
}

/// Времена с учётом батареи и ночи; совпали оба - по каждому времени меньшее, уровень ночной.
pub fn effective(s: &Settings, on_battery: bool, minute_of_day: u32) -> Times {
    let mut t = Times::from(s);
    let battery = s.battery_times && on_battery;
    if battery {
        t.dim_s = s.battery_dim_after_s;
        t.black_s = s.battery_black_after_s;
    }
    if s.night && in_night(s.night_from, s.night_to, minute_of_day) {
        let (d, b) = (s.night_dim_after_s, s.night_black_after_s);
        t.dim_s = if battery { t.dim_s.min(d) } else { d };
        t.black_s = if battery { t.black_s.min(b) } else { b };
        t.level_pct = s.night_level_pct;
    }
    t
}

/// Какая ступень должна быть сейчас. Исключения действуют только до показа оверлея.
pub fn pick_stage(t: impl Into<Times>, c: &Ctx) -> Stage {
    let s: Times = t.into();
    if c.paused {
        return Stage::None;
    }
    if c.forced {
        return Stage::Black;
    }
    if c.current == Stage::None && c.excluded {
        return Stage::None;
    }
    let idle_s = c.idle_ms / 1000;
    if idle_s >= s.black_s as u64 {
        Stage::Black
    } else if idle_s >= s.dim_s as u64 {
        Stage::Dim
    } else {
        Stage::None
    }
}

/// Ступень ниже показанной без нового ввода (сменились времена: батарея, ночь, настройки) -
/// оверлей остаётся как есть до ввода. Пауза и ввод снимают как раньше.
pub fn hold_stage(current: Stage, target: Stage, paused: bool, new_input: bool) -> Stage {
    if paused || new_input || target >= current {
        target
    } else {
        current
    }
}

/// Порог простоя (мс), с которого вообще что-то начинается.
pub fn first_threshold_ms(t: impl Into<Times>) -> u64 {
    let s: Times = t.into();
    s.dim_s.min(s.black_s) as u64 * 1000
}

pub fn target_alpha(t: impl Into<Times>, st: Stage) -> u8 {
    let s: Times = t.into();
    match st {
        Stage::None => 0,
        Stage::Dim => (s.level_pct.min(100) * 255 / 100) as u8,
        Stage::Black => 255,
    }
}

/// Решение по вводу на затемнённом экране при mouse_guard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Nudge {
    Wake,
    Ignore,
}

/// Без движения мыши столько мс накопленный путь обнуляется.
pub const GUARD_RESET_MS: u64 = 1500;

/// Ввод изменился: без события мыши (клавиатура, касание) или кнопка/колесо - будить;
/// только движение - будить, когда путь мыши дошёл до порога.
pub fn mouse_nudge(
    input_changed: bool,
    raw_mouse: bool,
    button: bool,
    moved_px: u32,
    threshold_px: u32,
) -> Nudge {
    if input_changed && (!raw_mouse || button || moved_px >= threshold_px) {
        Nudge::Wake
    } else {
        Nudge::Ignore
    }
}

/// Накопленный путь мыши (|dx|+|dy|) с обнулением после паузы в движении.
pub fn guard_add(acc: u32, last_move: u64, now: u64, d: u32) -> u32 {
    let base = if now.saturating_sub(last_move) >= GUARD_RESET_MS {
        0
    } else {
        acc
    };
    base.saturating_add(d)
}

pub const SOUND_HOLD_MS: u64 = 15_000;

/// Звук был меньше `hold_ms` назад; `last` == 0 - звука не было.
pub fn sound_recent(now: u64, last: u64, hold_ms: u64) -> bool {
    last != 0 && now.saturating_sub(last) < hold_ms
}

/// lock_on_black: чёрный досел до конца, а блокировки по этому простою ещё не было.
/// Гасятся не все экраны - только по простою: ручное гашение (клавиша, кнопка, угол) не блокирует.
pub fn lock_due(
    enabled: bool,
    stage: Stage,
    alpha: u8,
    locked: bool,
    forced: bool,
    all_screens: bool,
) -> bool {
    enabled && stage == Stage::Black && alpha == 255 && !locked && (all_screens || !forced)
}

/// Разница больше этой между последним вводом и последним событием мыши - ввод был не от мыши.
pub const INPUT_SLACK_MS: u32 = 50;

/// Последний ввод (LASTINPUTINFO) заметно позже последнего события мыши (время WM_INPUT):
/// после мыши была клавиатура или касание.
pub fn input_after_mouse(last_input: u32, mouse_time: u32) -> bool {
    let d = last_input.wrapping_sub(mouse_time);
    d < 1 << 31 && d > INPUT_SLACK_MS
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Monitor {
    /// Имя без `\\.\`: DISPLAY1, DISPLAY2, ...
    pub name: String,
    pub rect: Rect,
    pub primary: bool,
}

/// Геометрия оверлея: прямоугольник окна, регион (в координатах окна; None - всё окно)
/// и гасимые мониторы в координатах экрана.
#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    pub bounds: Rect,
    pub region: Option<Vec<Rect>>,
    pub blanked: Vec<Rect>,
    /// Гасятся все подключённые мониторы.
    pub all: bool,
}

pub fn screen_name(device: &str) -> &str {
    device.strip_prefix(r"\\.\").unwrap_or(device)
}

/// Гасятся мониторы из `blank`; ни один из них не подключён (или список пуст) - только основной.
/// Оверлей - по объединению гасимых; если гасимых несколько, но не все, - регион из них.
pub fn overlay_layout(mons: &[Monitor], blank: &[String]) -> Layout {
    let mut keep: Vec<Rect> = mons
        .iter()
        .filter(|m| blank.iter().any(|s| s.eq_ignore_ascii_case(&m.name)))
        .map(|m| m.rect)
        .collect();
    if keep.is_empty() {
        keep.extend(mons.iter().filter(|m| m.primary).map(|m| m.rect));
    }
    let mut b = keep.first().copied().unwrap_or(Rect {
        l: 0,
        t: 0,
        r: 0,
        b: 0,
    });
    for r in &keep {
        b.l = b.l.min(r.l);
        b.t = b.t.min(r.t);
        b.r = b.r.max(r.r);
        b.b = b.b.max(r.b);
    }
    let all = keep.len() == mons.len();
    let region = (keep.len() > 1 && !all).then(|| {
        keep.iter()
            .map(|r| Rect {
                l: r.l - b.l,
                t: r.t - b.t,
                r: r.r - b.l,
                b: r.b - b.t,
            })
            .collect()
    });
    Layout {
        bounds: b,
        region,
        blanked: keep,
        all,
    }
}

/// Экран для окна настроек.
#[derive(Clone, PartialEq, Debug)]
pub struct ScreenInfo {
    pub name: String,
    pub w: i32,
    pub h: i32,
    pub primary: bool,
}

/// Основной первым, затем слева направо.
pub fn screen_list(mons: &[Monitor]) -> Vec<ScreenInfo> {
    let mut v: Vec<&Monitor> = mons.iter().collect();
    sort_small(&mut v, |a, b| {
        (!a.primary, a.rect.l, a.rect.t) < (!b.primary, b.rect.l, b.rect.t)
    });
    v.into_iter()
        .map(|m| ScreenInfo {
            name: m.name.clone(),
            w: m.rect.r - m.rect.l,
            h: m.rect.b - m.rect.t,
            primary: m.primary,
        })
        .collect()
}

/// Сортировка вставками (устойчивая): списки здесь короткие, а стандартная сортировка
/// весит килобайты на каждый тип.
pub fn sort_small<T>(v: &mut [T], less: impl Fn(&T, &T) -> bool) {
    for i in 1..v.len() {
        let mut j = i;
        while j > 0 && less(&v[j], &v[j - 1]) {
            v.swap(j, j - 1);
            j -= 1;
        }
    }
}

/// Какие экраны (по порядку `screens`) гасятся: из `blank`; ни один не подключён - основной.
pub fn screens_on(blank: &[String], screens: &[ScreenInfo]) -> Vec<bool> {
    let mut on: Vec<bool> = screens
        .iter()
        .map(|s| blank.iter().any(|b| b.eq_ignore_ascii_case(&s.name)))
        .collect();
    if !on.contains(&true) {
        for (o, s) in on.iter_mut().zip(screens) {
            *o = s.primary;
        }
    }
    on
}

/// Новый blank_screens после нажатия на экран `k`; None - снять последний гасимый нельзя.
/// Гасится только основной - пустой список (поведение 0.7.1).
pub fn toggle_screen(blank: &[String], screens: &[ScreenInfo], k: usize) -> Option<Vec<String>> {
    let mut on = screens_on(blank, screens);
    let o = on.get_mut(k)?;
    *o = !*o;
    if !on.contains(&true) {
        return None;
    }
    let only_primary = on.iter().zip(screens).all(|(&o, s)| o == s.primary);
    Some(if only_primary {
        Vec::new()
    } else {
        on.iter()
            .zip(screens)
            .filter(|(&o, _)| o)
            .map(|(_, s)| s.name.to_ascii_uppercase())
            .collect()
    })
}

/// Курсор (x, y) не дальше 2 px от угла `c` монитора `m`.
pub fn in_corner(c: Corner, x: i32, y: i32, m: Rect) -> bool {
    let left = x - m.l <= 2;
    let right = (m.r - 1) - x <= 2;
    let top = y - m.t <= 2;
    let bottom = (m.b - 1) - y <= 2;
    if !m.contains(x, y) {
        return false;
    }
    match c {
        Corner::None => false,
        Corner::TopLeft => left && top,
        Corner::TopRight => right && top,
        Corner::BottomLeft => left && bottom,
        Corner::BottomRight => right && bottom,
    }
}

/// Удержание курсора в углу: Fire один раз после `hold_ms` непрерывно; повтор - только
/// после выхода из угла. `blocked` (кнопка зажата, пауза, экран уже гаснет) в углу расходует удержание.
#[derive(Default)]
pub struct CornerHold {
    since: Option<u64>,
    fired: bool,
}

impl CornerHold {
    pub fn step(&mut self, in_corner: bool, blocked: bool, now: u64, hold_ms: u64) -> bool {
        if !in_corner {
            self.since = None;
            self.fired = false;
            return false;
        }
        // в углу, пока срабатывание заблокировано, - удержание израсходовано до выхода из угла
        if blocked || self.fired {
            self.since = None;
            self.fired = true;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_sub(since) >= hold_ms {
            self.since = None;
            self.fired = true;
            return true;
        }
        false
    }
}

/// Период общего тика панели и угла, мс.
pub const TB_TICK_MS: u64 = 150;

/// Сколько ждать от тика, на котором курсор впервые найден в углу: он вошёл туда в среднем
/// на полтика раньше, поэтому удержание отсчитывается от ожидаемого момента входа.
pub fn corner_wait_ms(hold_ms: u32) -> u64 {
    (hold_ms as u64).saturating_sub(TB_TICK_MS / 2)
}

/// "HH:MM" -> минуты суток.
pub fn parse_hhmm(v: &str) -> Option<u32> {
    let (h, m) = v.trim().split_once(':')?;
    let (h, m) = (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn hhmm_text(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Альфа в момент `elapsed_ms` перехода from -> to длительностью `dur_ms`.
pub fn fade_alpha(from: u8, to: u8, elapsed_ms: u64, dur_ms: u32) -> u8 {
    if dur_ms == 0 || elapsed_ms >= dur_ms as u64 {
        return to;
    }
    let k = smoothstep(elapsed_ms as f32 / dur_ms as f32);
    let v = from as f32 + (to as f32 - from as f32) * k;
    v.round().clamp(0.0, 255.0) as u8
}

pub fn process_excluded(list: &[String], exe: &str) -> bool {
    let exe = exe.to_lowercase();
    list.contains(&exe)
}

pub fn parse_hotkey(text: &str) -> Option<Hotkey> {
    let mut mods = 0;
    let mut vk = None;
    for part in text.split('+') {
        let p = part.trim().to_lowercase();
        match p.as_str() {
            "ctrl" | "control" => mods |= 2,
            "alt" => mods |= 1,
            "shift" => mods |= 4,
            "win" => mods |= 8,
            _ => {
                if vk.is_some() {
                    return None;
                }
                vk = Some(key_code(&p)?);
            }
        }
    }
    if mods == 0 {
        return None;
    }
    Some(Hotkey { mods, vk: vk? })
}

fn key_code(p: &str) -> Option<u32> {
    let b = p.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    if let Some(n) = p.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    match p {
        "space" => Some(0x20),
        "enter" => Some(0x0D),
        "tab" => Some(0x09),
        "esc" | "escape" => Some(0x1B),
        _ => None,
    }
}

fn num(v: &str, min: u32, max: u32, def: u32) -> u32 {
    match v.trim().parse::<u32>() {
        Ok(n) if (min..=max).contains(&n) => n,
        _ => def,
    }
}

fn flag(v: &str, def: bool) -> bool {
    match v.trim() {
        "1" => true,
        "0" => false,
        _ => def,
    }
}

pub fn parse_ini(text: &str) -> Settings {
    let d = Settings::default();
    let mut s = d.clone();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with(';')
            || line.starts_with('#')
            || line.starts_with('[')
        {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k.trim().to_lowercase().as_str() {
            "dim_after_s" => s.dim_after_s = num(v, 1, 86400, d.dim_after_s),
            "dim_level_pct" => s.dim_level_pct = num(v, 1, 100, d.dim_level_pct),
            "black_after_s" => s.black_after_s = num(v, 1, 86400, d.black_after_s),
            "fade_ms" => s.fade_ms = num(v, 0, 10000, d.fade_ms),
            "exclude_fullscreen" => s.exclude_fullscreen = flag(v, d.exclude_fullscreen),
            "respect_display_requests" => {
                s.respect_display_requests = flag(v, d.respect_display_requests)
            }
            "exclude_processes" => {
                s.exclude_processes = v
                    .split(',')
                    .map(|p| p.trim().to_lowercase())
                    .filter(|p| !p.is_empty())
                    .collect()
            }
            "hotkey_blackout" => {
                s.hotkey = if v.is_empty() {
                    None
                } else {
                    parse_hotkey(v).or(d.hotkey)
                }
            }
            "log" => s.log = flag(v, d.log),
            "taskbar_dim" => s.taskbar_dim = flag(v, d.taskbar_dim),
            "taskbar_level_pct" => s.taskbar_level_pct = num(v, 1, 100, d.taskbar_level_pct),
            "tray_icon" => s.tray_icon = flag(v, d.tray_icon),
            "taskbar_look_windows" => {
                s.taskbar_look_windows = TbLook::parse(v).unwrap_or(d.taskbar_look_windows)
            }
            "taskbar_look_desktop" => {
                s.taskbar_look_desktop = TbLook::parse(v).unwrap_or(d.taskbar_look_desktop)
            }
            "taskbar_hide_peek" => s.taskbar_hide_peek = flag(v, d.taskbar_hide_peek),
            "desktop_icons_hide" => s.desktop_icons_hide = flag(v, d.desktop_icons_hide),
            "lang" => s.lang = LangPref::parse(v).unwrap_or(d.lang),
            "battery_times" => s.battery_times = flag(v, d.battery_times),
            "battery_dim_after_s" => {
                s.battery_dim_after_s = num(v, 1, 86400, d.battery_dim_after_s)
            }
            "battery_black_after_s" => {
                s.battery_black_after_s = num(v, 1, 86400, d.battery_black_after_s)
            }
            "night" => s.night = flag(v, d.night),
            "night_from" => s.night_from = parse_hhmm(v).unwrap_or(d.night_from),
            "night_to" => s.night_to = parse_hhmm(v).unwrap_or(d.night_to),
            "night_dim_after_s" => s.night_dim_after_s = num(v, 1, 86400, d.night_dim_after_s),
            "night_black_after_s" => {
                s.night_black_after_s = num(v, 1, 86400, d.night_black_after_s)
            }
            "night_level_pct" => s.night_level_pct = num(v, 1, 100, d.night_level_pct),
            "mouse_guard" => s.mouse_guard = flag(v, d.mouse_guard),
            "mouse_guard_px" => s.mouse_guard_px = num(v, 10, 2000, d.mouse_guard_px),
            "corner" => s.corner = Corner::parse(v).unwrap_or(d.corner),
            "corner_hold_ms" => s.corner_hold_ms = num(v, 100, 10000, d.corner_hold_ms),
            "sound_keeps_on" => s.sound_keeps_on = flag(v, d.sound_keeps_on),
            "blank_screens" => {
                s.blank_screens = v
                    .split(',')
                    .map(|p| screen_name(p.trim()).to_ascii_uppercase())
                    .filter(|p| !p.is_empty())
                    .collect()
            }
            "lock_on_black" => s.lock_on_black = flag(v, d.lock_on_black),
            "reddot_last" => s.reddot_last = DotState::parse(v),
            _ => {}
        }
    }
    s
}

pub fn hotkey_text(h: Hotkey) -> String {
    let mut t = String::new();
    for (m, name) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")] {
        if h.mods & m != 0 {
            t.push_str(name);
            t.push('+');
        }
    }
    match h.vk {
        0x30..=0x39 | 0x41..=0x5A => t.push(h.vk as u8 as char),
        0x70..=0x87 => t.push_str(&format!("F{}", h.vk - 0x70 + 1)),
        0x20 => t.push_str("Space"),
        0x0D => t.push_str("Enter"),
        0x09 => t.push_str("Tab"),
        _ => t.push_str("Esc"),
    }
    t
}

/// Текст ini с комментариями; разбор `parse_ini` возвращает те же значения.
pub fn to_ini(s: &Settings) -> String {
    let b = |v: bool| if v { 1 } else { 0 };
    let hk = s.hotkey.map(hotkey_text).unwrap_or_default();
    format!(
        "\u{feff}; OledOff - настройки (удобнее менять в окне настроек). Строки с ; - комментарии.\r\n\
; Некорректное значение заменяется умолчанием.\r\n\r\n\
; Через сколько секунд простоя начать затемнение.\r\ndim_after_s={}\r\n\
; Насколько затемнять на первой ступени, % (1-100).\r\ndim_level_pct={}\r\n\
; Через сколько секунд простоя залить экран чистым чёрным.\r\n\
; Если меньше dim_after_s - ступень затемнения пропускается.\r\nblack_after_s={}\r\n\
; Длительность плавного перехода, мс.\r\nfade_ms={}\r\n\
; 1 - не гасить, когда активное окно занимает весь монитор.\r\nexclude_fullscreen={}\r\n\
; 1 - не гасить, когда программа (плеер, браузер с видео) просит не выключать экран.\r\nrespect_display_requests={}\r\n\
; Программы-исключения: имена exe через запятую, регистр не важен (например: vlc.exe, game.exe).\r\nexclude_processes={}\r\n\
; Горячая клавиша \"погасить сейчас\". Пусто - выключена.\r\nhotkey_blackout={}\r\n\
; 1 - вести OledOff.log рядом с exe.\r\nlog={}\r\n\
; 1 - приглушать панель задач (светлеет, когда подводите мышь).\r\ntaskbar_dim={}\r\n\
; Насколько темнить панель задач, % (1-100).\r\ntaskbar_level_pct={}\r\n\
; 1 - показывать значок в трее. При 0 настройки открываются повторным запуском программы.\r\ntray_icon={}\r\n\
; Вид панели задач, когда есть окна или открыт Пуск/поиск: normal, black, clear или blur.\r\ntaskbar_look_windows={}\r\n\
; Вид панели задач на пустом рабочем столе: normal, black, clear или blur.\r\ntaskbar_look_desktop={}\r\n\
; 1 - скрыть кнопку \"свернуть все окна\" в углу панели.\r\ntaskbar_hide_peek={}\r\n\
; 1 - прятать значки рабочего стола; видны, пока мышь над рабочим столом.\r\ndesktop_icons_hide={}\r\n\
; Язык интерфейса (interface language): auto, ru, en или zh.\r\nlang={}\r\n\
; 1 - от батареи свои времена (battery_dim_after_s, battery_black_after_s).\r\nbattery_times={}\r\n\
; От батареи: через сколько секунд простоя затемнить.\r\nbattery_dim_after_s={}\r\n\
; От батареи: через сколько секунд простоя погасить.\r\nbattery_black_after_s={}\r\n\
; 1 - ночной режим: ночью свои времена и уровень затемнения.\r\n\
; Если совпали ночь и батарея, действует меньшее время.\r\nnight={}\r\n\
; Начало и конец ночи, ЧЧ:ММ. Одинаковые - ночь не действует.\r\nnight_from={}\r\nnight_to={}\r\n\
; Ночью: через сколько секунд простоя затемнить.\r\nnight_dim_after_s={}\r\n\
; Ночью: через сколько секунд простоя погасить.\r\nnight_black_after_s={}\r\n\
; Ночью: насколько затемнять, % (1-100).\r\nnight_level_pct={}\r\n\
; 1 - не будить экран от случайного толчка мыши: будит движение дальше порога, клавиши и щелчки.\r\nmouse_guard={}\r\n\
; Порог движения мыши (10-2000), в единицах датчика мыши; при обычной скорости указателя это примерно точки экрана.\r\nmouse_guard_px={}\r\n\
; Угол экрана \"погасить сейчас\": none (выключено), tl, tr, bl или br.\r\ncorner={}\r\n\
; Сколько миллисекунд держать мышь в углу (100-10000).\r\ncorner_hold_ms={}\r\n\
; 1 - не гасить, пока идёт звонок или играет звук.\r\nsound_keeps_on={}\r\n\
; Экраны, которые гасить: имена через запятую (например: DISPLAY1, DISPLAY2). Пусто - только основной.\r\nblank_screens={}\r\n\
; 1 - блокировать компьютер, когда экран погас, и выключить монитор.\r\nlock_on_black={}\r\n\
; Последняя команда красной точке из окна настроек: off, on, blink или пусто.\r\nreddot_last={}\r\n",
        s.dim_after_s,
        s.dim_level_pct,
        s.black_after_s,
        s.fade_ms,
        b(s.exclude_fullscreen),
        b(s.respect_display_requests),
        s.exclude_processes.join(", "),
        hk,
        b(s.log),
        b(s.taskbar_dim),
        s.taskbar_level_pct,
        b(s.tray_icon),
        s.taskbar_look_windows.name(),
        s.taskbar_look_desktop.name(),
        b(s.taskbar_hide_peek),
        b(s.desktop_icons_hide),
        s.lang.name(),
        b(s.battery_times),
        s.battery_dim_after_s,
        s.battery_black_after_s,
        b(s.night),
        hhmm_text(s.night_from),
        hhmm_text(s.night_to),
        s.night_dim_after_s,
        s.night_black_after_s,
        s.night_level_pct,
        b(s.mouse_guard),
        s.mouse_guard_px,
        s.corner.name(),
        s.corner_hold_ms,
        b(s.sound_keeps_on),
        s.blank_screens.join(", "),
        b(s.lock_on_black),
        s.reddot_last.map_or("", DotState::name)
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IniSource {
    Current,
    /// Переименование OledLite -> OledOff: взять файл под старым именем.
    Migrate,
    Defaults,
}

pub fn ini_source(current_exists: bool, old_exists: bool) -> IniSource {
    if current_exists {
        IniSource::Current
    } else if old_exists {
        IniSource::Migrate
    } else {
        IniSource::Defaults
    }
}

/// Оболочка Windows (Пуск, поиск, флайауты трея): под ней слой панели задач убирается.
pub fn is_shell_class(c: &str) -> bool {
    matches!(
        c,
        "Windows.UI.Core.CoreWindow"
            | "NotifyIconOverflowWindow"
            | "TaskListThumbnailWnd"
            | "XamlExplorerHostIslandWindow"
    )
}

/// Панель видна на экране `w`x`h`, если в экран попадает полоса не тоньше 8 px
/// (автоскрытая панель оставляет 1-2 px).
pub fn tray_on_screen(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> bool {
    r.min(w) - l.max(0) >= 8 && b.min(h) - t.max(0) >= 8
}

/// Вид панели задач (ACCENT_POLICY на Shell_TrayWnd).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TbLook {
    Normal,
    Black,
    Clear,
    Blur,
}

impl TbLook {
    pub const ALL: [TbLook; 4] = [TbLook::Normal, TbLook::Black, TbLook::Clear, TbLook::Blur];

    pub fn name(self) -> &'static str {
        match self {
            TbLook::Normal => "normal",
            TbLook::Black => "black",
            TbLook::Clear => "clear",
            TbLook::Blur => "blur",
        }
    }

    pub fn parse(v: &str) -> Option<TbLook> {
        let v = v.trim().to_lowercase();
        TbLook::ALL.into_iter().find(|l| l.name() == v)
    }
}

/// Какой вид применить: на пустом рабочем столе (без окон, без Пуска/поиска) - рабочий стол, иначе - окна.
pub fn taskbar_look(
    windows: TbLook,
    desktop: TbLook,
    desktop_empty: bool,
    shell_open: bool,
) -> TbLook {
    if desktop_empty && !shell_open {
        desktop
    } else {
        windows
    }
}

/// Окна рабочего стола и панелей задач: окнами приложений не считаются.
pub fn is_desktop_chrome(c: &str) -> bool {
    matches!(
        c,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

/// Пуск, поиск, флайауты или Task View на переднем плане.
pub fn is_shell_open(c: &str) -> bool {
    is_shell_class(c) || c == "MultitaskingViewFrame"
}

pub const TB_RETURN_DELAY_MS: u64 = 400;

/// Должен ли слой панели быть включён: мышь не над панелью уже 400 мс и панель не скрыта.
pub fn taskbar_layer_on(hidden: bool, hover: bool, now: u64, last_hover: u64) -> bool {
    !hidden && !hover && now.saturating_sub(last_hover) >= TB_RETURN_DELAY_MS
}

/// Нужен ли общий тик 150 мс панели и стола: монитор включён и работает хоть одна функция.
/// Пауза снимает только слой затемнения и угол экрана: вид панели, полоска и значки на паузе работают.
pub fn tb_tick_needed(s: &Settings, display_on: bool, paused: bool) -> bool {
    tb_work_needed(s, display_on, paused) || (display_on && s.corner != Corner::None && !paused)
}

/// Тику нужна работа панели и стола (без угла экрана: углу хватает одного GetCursorPos).
pub fn tb_work_needed(s: &Settings, display_on: bool, paused: bool) -> bool {
    display_on
        && (s.taskbar_look_windows != TbLook::Normal
            || s.taskbar_look_desktop != TbLook::Normal
            || s.taskbar_hide_peek
            || s.desktop_icons_hide
            || (s.taskbar_dim && !paused))
}

pub const ICONS_HIDE_DELAY_MS: u64 = 2000;

/// Окно под курсором - рабочий стол: его корень Progman или WorkerW (внутри - SHELLDLL_DefView и список значков).
pub fn is_desktop_root(root_class: &str) -> bool {
    matches!(root_class, "Progman" | "WorkerW")
}

/// С рабочим столом работают: мышь над ним, у Explorer открыто меню стола или идёт
/// переименование значка; активный стол (после Win+D, закрытия последнего окна) - только
/// при вводе меньше 2 с назад, иначе при простое значки были бы видны вечно.
pub fn desktop_in_use(
    cursor_over: bool,
    foreground: bool,
    menu_or_edit: bool,
    idle_ms: u64,
) -> bool {
    cursor_over || (foreground && idle_ms < ICONS_HIDE_DELAY_MS) || menu_or_edit
}

/// Должны ли значки рабочего стола быть видны: функция выключена, со столом работают,
/// последняя работа со столом была меньше 2 с назад, или кнопка мыши зажата при видимых
/// значках (перетаскивание - не прятать посреди него).
pub fn icons_visible(
    enabled: bool,
    in_use: bool,
    button_held: bool,
    shown: bool,
    now: u64,
    last_use: u64,
) -> bool {
    !enabled
        || in_use
        || (button_held && shown)
        || now.saturating_sub(last_use) < ICONS_HIDE_DELAY_MS
}

/// Простой по GetTickCount и моменту последнего ввода (оба 32-битные, с переполнением).
/// Ввод «позже текущего времени» (разница 2^31 и больше) - простоя нет.
pub fn idle_between(now: u32, last_input: u32) -> u64 {
    let d = now.wrapping_sub(last_input);
    if d >= 1 << 31 {
        0
    } else {
        d as u64
    }
}

/// Окно выше чёрного оверлея закрывает часть экрана `w`x`h` не меньше 16x16 px
/// (служебные окна 1x1 не в счёт).
pub fn covers_screen(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> bool {
    r.min(w) - l.max(0) >= 16 && b.min(h) - t.max(0) >= 16
}

/// Событие питания из WM_POWERBROADCAST.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PowerEvent {
    /// GUID_CONSOLE_DISPLAY_STATE: 0 - выключен, 1 - включён, 2 - приглушён.
    Display(u32),
    Suspend,
    Resume,
}

/// Состояние монитора после события; None - после сна не известно, его надо запросить заново
/// (повторная подписка на GUID_CONSOLE_DISPLAY_STATE сразу присылает текущее значение).
impl PowerEvent {
    /// Код для wParam отложенного сообщения.
    pub fn code(self) -> usize {
        match self {
            PowerEvent::Display(v) => v as usize & 0xff,
            PowerEvent::Suspend => 0x100,
            PowerEvent::Resume => 0x101,
        }
    }

    pub fn from_code(c: usize) -> PowerEvent {
        match c {
            0x100 => PowerEvent::Suspend,
            0x101 => PowerEvent::Resume,
            v => PowerEvent::Display(v as u32),
        }
    }
}

pub fn display_after(ev: PowerEvent) -> Option<bool> {
    match ev {
        PowerEvent::Display(v) => Some(v != 0),
        PowerEvent::Suspend => Some(false),
        PowerEvent::Resume => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(idle_s: u64) -> Ctx {
        Ctx {
            idle_ms: idle_s * 1000,
            paused: false,
            forced: false,
            excluded: false,
            current: Stage::None,
        }
    }

    #[test]
    fn stages_by_idle() {
        let s = Settings::default();
        assert_eq!(
            pick_stage(
                &s,
                &Ctx {
                    idle_ms: 44_999,
                    ..ctx(0)
                }
            ),
            Stage::None
        );
        assert_eq!(pick_stage(&s, &ctx(45)), Stage::Dim);
        assert_eq!(pick_stage(&s, &ctx(59)), Stage::Dim);
        assert_eq!(pick_stage(&s, &ctx(60)), Stage::Black);
        assert_eq!(pick_stage(&s, &ctx(0)), Stage::None);
    }

    #[test]
    fn dim_skipped_when_black_first() {
        let s = Settings {
            dim_after_s: 60,
            black_after_s: 30,
            ..Settings::default()
        };
        assert_eq!(pick_stage(&s, &ctx(29)), Stage::None);
        assert_eq!(pick_stage(&s, &ctx(30)), Stage::Black);
        assert_eq!(pick_stage(&s, &ctx(100)), Stage::Black);
    }

    #[test]
    fn pause_and_exclusion() {
        let s = Settings::default();
        assert_eq!(
            pick_stage(
                &s,
                &Ctx {
                    paused: true,
                    ..ctx(100)
                }
            ),
            Stage::None
        );
        assert_eq!(
            pick_stage(
                &s,
                &Ctx {
                    paused: true,
                    forced: true,
                    ..ctx(0)
                }
            ),
            Stage::None
        );
        assert_eq!(
            pick_stage(
                &s,
                &Ctx {
                    excluded: true,
                    ..ctx(100)
                }
            ),
            Stage::None
        );
        // оверлей уже показан - исключения не отменяют
        let c = Ctx {
            excluded: true,
            current: Stage::Dim,
            ..ctx(100)
        };
        assert_eq!(pick_stage(&s, &c), Stage::Black);
    }

    #[test]
    fn forced_is_black() {
        let s = Settings::default();
        assert_eq!(
            pick_stage(
                &s,
                &Ctx {
                    forced: true,
                    excluded: true,
                    ..ctx(0)
                }
            ),
            Stage::Black
        );
    }

    #[test]
    fn alpha_levels() {
        let s = Settings::default();
        assert_eq!(target_alpha(&s, Stage::None), 0);
        assert_eq!(target_alpha(&s, Stage::Dim), 153);
        assert_eq!(target_alpha(&s, Stage::Black), 255);
        assert_eq!(first_threshold_ms(&s), 45_000);
    }

    #[test]
    fn smoothstep_curve() {
        assert_eq!(smoothstep(0.0), 0.0);
        assert_eq!(smoothstep(1.0), 1.0);
        assert_eq!(smoothstep(0.5), 0.5);
        assert_eq!(smoothstep(-3.0), 0.0);
        assert_eq!(smoothstep(7.0), 1.0);
        assert!(smoothstep(0.25) < 0.25 && smoothstep(0.75) > 0.75);
    }

    #[test]
    fn fade_interpolation() {
        assert_eq!(fade_alpha(0, 255, 0, 750), 0);
        assert_eq!(fade_alpha(0, 255, 375, 750), 128);
        assert_eq!(fade_alpha(0, 255, 750, 750), 255);
        assert_eq!(fade_alpha(200, 0, 5000, 150), 0);
        assert_eq!(fade_alpha(0, 255, 10, 0), 255);
    }

    #[test]
    fn hotkey_parsing() {
        assert_eq!(
            parse_hotkey("Ctrl+Alt+B"),
            Some(Hotkey {
                mods: 3,
                vk: b'B' as u32
            })
        );
        assert_eq!(
            parse_hotkey(" shift + f12 "),
            Some(Hotkey { mods: 4, vk: 0x7B })
        );
        assert_eq!(
            parse_hotkey("Win+Space"),
            Some(Hotkey { mods: 8, vk: 0x20 })
        );
        assert_eq!(parse_hotkey("B"), None);
        assert_eq!(parse_hotkey("Ctrl+Alt"), None);
        assert_eq!(parse_hotkey("Ctrl+Foo"), None);
        assert_eq!(parse_hotkey("Ctrl+A+B"), None);
        assert_eq!(parse_hotkey("Ctrl+F25"), None);
    }

    #[test]
    fn ini_defaults_on_garbage() {
        let d = Settings::default();
        assert_eq!(parse_ini(""), d);
        assert_eq!(parse_ini("\u{0}\u{1}мусор без равно\n=\n[x]\n"), d);
        let bad = "dim_after_s=abc\ndim_level_pct=0\nblack_after_s=-5\nfade_ms=99999\nlog=yes\nhotkey_blackout=Foo";
        assert_eq!(parse_ini(bad), d);
    }

    #[test]
    fn ini_values() {
        let t = "\u{feff}; c\r\n dim_after_s = 10 \r\nDIM_LEVEL_PCT=80\r\nblack_after_s=20\r\nfade_ms=0\r\n\
                 exclude_fullscreen=0\r\nrespect_display_requests=0\r\n\
                 exclude_processes= VLC.exe , Game.EXE,,\r\nhotkey_blackout=\r\nlog=1\r\n";
        let s = parse_ini(t);
        assert_eq!(
            (s.dim_after_s, s.dim_level_pct, s.black_after_s, s.fade_ms),
            (10, 80, 20, 0)
        );
        assert!(!s.exclude_fullscreen && !s.respect_display_requests && s.log);
        assert_eq!(s.exclude_processes, vec!["vlc.exe", "game.exe"]);
        assert_eq!(s.hotkey, None);
        assert!(process_excluded(&s.exclude_processes, "VLC.EXE"));
        assert!(!process_excluded(&s.exclude_processes, "vlc"));
    }

    #[test]
    fn default_ini_parses_to_defaults() {
        assert_eq!(
            parse_ini(&to_ini(&Settings::default())),
            Settings::default()
        );
    }

    #[test]
    fn ini_roundtrip() {
        let s = Settings {
            dim_after_s: 5,
            dim_level_pct: 90,
            black_after_s: 1800,
            fade_ms: 3000,
            exclude_fullscreen: false,
            respect_display_requests: false,
            exclude_processes: vec!["a.exe".into(), "b c.exe".into()],
            hotkey: Some(Hotkey {
                mods: 4 | 8,
                vk: 0x7B,
            }),
            log: true,
            taskbar_dim: false,
            taskbar_level_pct: 10,
            tray_icon: false,
            taskbar_look_windows: TbLook::Clear,
            taskbar_look_desktop: TbLook::Normal,
            taskbar_hide_peek: true,
            desktop_icons_hide: true,
            lang: LangPref::En,
            battery_times: true,
            battery_dim_after_s: 1,
            battery_black_after_s: 86400,
            night: true,
            night_from: 0,
            night_to: 23 * 60 + 59,
            night_dim_after_s: 7,
            night_black_after_s: 9,
            night_level_pct: 100,
            mouse_guard: true,
            mouse_guard_px: 500,
            corner: Corner::BottomLeft,
            corner_hold_ms: 10000,
            sound_keeps_on: true,
            blank_screens: vec!["DISPLAY2".into(), "DISPLAY3".into()],
            lock_on_black: true,
            reddot_last: Some(DotState::Blink),
        };
        assert_eq!(parse_ini(&to_ini(&s)), s);
        let none = Settings { hotkey: None, ..s };
        assert_eq!(parse_ini(&to_ini(&none)), none);
    }

    #[test]
    fn lang_key() {
        assert_eq!(parse_ini("dim_after_s=45\r\n").lang, LangPref::Auto);
        assert_eq!(parse_ini("lang=en").lang, LangPref::En);
        assert_eq!(parse_ini("LANG = RU").lang, LangPref::Ru);
        assert_eq!(parse_ini("lang=xx").lang, LangPref::Auto);
        assert!(to_ini(&Settings::default()).contains("\r\nlang=auto\r\n"));
    }

    #[test]
    fn taskbar_keys() {
        let d = Settings::default();
        assert!(d.taskbar_dim && d.taskbar_level_pct == 50);
        // старый ini без новых ключей
        assert_eq!(parse_ini("dim_after_s=45\r\n"), d);
        assert!(!parse_ini("taskbar_dim=0").taskbar_dim);
        assert_eq!(parse_ini("taskbar_level_pct=0"), d);
        assert_eq!(parse_ini("taskbar_level_pct=101"), d);
        assert_eq!(parse_ini("taskbar_level_pct=30").taskbar_level_pct, 30);
    }

    #[test]
    fn ini_source_choice() {
        assert_eq!(ini_source(true, true), IniSource::Current);
        assert_eq!(ini_source(true, false), IniSource::Current);
        assert_eq!(ini_source(false, true), IniSource::Migrate);
        assert_eq!(ini_source(false, false), IniSource::Defaults);
    }

    #[test]
    fn tray_icon_key() {
        assert!(Settings::default().tray_icon);
        // старый ini без ключа
        assert!(parse_ini("dim_after_s=45\r\nlog=1\r\n").tray_icon);
        assert!(!parse_ini("tray_icon=0").tray_icon);
        assert!(parse_ini("tray_icon=1").tray_icon);
        assert!(parse_ini("tray_icon=да").tray_icon);
        for on in [true, false] {
            let s = Settings {
                tray_icon: on,
                ..Settings::default()
            };
            assert_eq!(parse_ini(&to_ini(&s)).tray_icon, on);
        }
    }

    #[test]
    fn taskbar_look_keys() {
        let d = Settings::default();
        assert_eq!(d.taskbar_look_windows, TbLook::Black);
        assert_eq!(d.taskbar_look_desktop, TbLook::Blur);
        assert!(!d.taskbar_hide_peek);
        assert_eq!(parse_ini("dim_after_s=45"), d);
        let s = parse_ini(
            "taskbar_look_windows=Clear\r\ntaskbar_look_desktop=normal\r\ntaskbar_hide_peek=1\r\n",
        );
        assert_eq!(s.taskbar_look_windows, TbLook::Clear);
        assert_eq!(s.taskbar_look_desktop, TbLook::Normal);
        assert!(s.taskbar_hide_peek);
        assert_eq!(
            parse_ini("taskbar_look_windows=red\r\ntaskbar_look_desktop="),
            d
        );
        for w in TbLook::ALL {
            for k in TbLook::ALL {
                for peek in [false, true] {
                    let s = Settings {
                        taskbar_look_windows: w,
                        taskbar_look_desktop: k,
                        taskbar_hide_peek: peek,
                        ..d.clone()
                    };
                    assert_eq!(parse_ini(&to_ini(&s)), s);
                }
            }
        }
    }

    #[test]
    fn taskbar_look_choice() {
        use TbLook::*;
        // (окна, стол, стол пуст, оболочка открыта) -> вид
        assert_eq!(taskbar_look(Black, Blur, false, false), Black);
        assert_eq!(taskbar_look(Black, Blur, true, false), Blur);
        assert_eq!(taskbar_look(Black, Blur, true, true), Black);
        assert_eq!(taskbar_look(Black, Blur, false, true), Black);
        assert_eq!(taskbar_look(Normal, Clear, true, false), Clear);
        assert_eq!(taskbar_look(Clear, Normal, true, false), Normal);
        assert_eq!(taskbar_look(Normal, Normal, true, false), Normal);
        assert!(is_desktop_chrome("Progman") && !is_desktop_chrome("Notepad"));
        assert!(
            is_shell_open("MultitaskingViewFrame") && is_shell_open("Windows.UI.Core.CoreWindow")
        );
        assert!(!is_shell_open("Chrome_WidgetWin_1"));
    }

    #[test]
    fn hotkey_text_roundtrip() {
        for t in [
            "Ctrl+Alt+B",
            "Shift+F12",
            "Ctrl+Win+Space",
            "Alt+7",
            "Ctrl+Enter",
            "Alt+Tab",
            "Ctrl+Esc",
        ] {
            assert_eq!(hotkey_text(parse_hotkey(t).unwrap()), t);
        }
    }

    #[test]
    fn taskbar_layer_rules() {
        assert!(taskbar_layer_on(false, false, 10_000, 0));
        assert!(!taskbar_layer_on(false, true, 10_000, 10_000));
        assert!(!taskbar_layer_on(false, false, 10_300, 10_000));
        assert!(taskbar_layer_on(false, false, 10_400, 10_000));
        assert!(!taskbar_layer_on(true, false, 10_000, 0));
    }

    #[test]
    fn desktop_icons_key() {
        let d = Settings::default();
        assert!(!d.desktop_icons_hide);
        // старый ini без ключа
        assert!(!parse_ini("dim_after_s=45\r\ntaskbar_hide_peek=1\r\n").desktop_icons_hide);
        assert!(parse_ini("desktop_icons_hide=1").desktop_icons_hide);
        assert!(!parse_ini("desktop_icons_hide=x").desktop_icons_hide);
        for on in [true, false] {
            let s = Settings {
                desktop_icons_hide: on,
                ..d.clone()
            };
            assert_eq!(parse_ini(&to_ini(&s)), s);
        }
    }

    #[test]
    fn desktop_icons_rules() {
        // функция выключена - видны всегда
        assert!(icons_visible(false, false, false, false, 100_000, 0));
        // со столом работают
        assert!(icons_visible(true, true, false, false, 100_000, 0));
        // ушла 1999 мс назад - ещё видны, 2000 - спрятаны
        assert!(icons_visible(true, false, false, true, 101_999, 100_000));
        assert!(!icons_visible(true, false, false, true, 102_000, 100_000));
        // со столом ещё не работали - прятать сразу
        assert!(!icons_visible(true, false, false, true, 100_000, 0));
        // кнопка зажата (перетаскивание): видимые не прятать, спрятанные не показывать
        assert!(icons_visible(true, false, true, true, 200_000, 0));
        assert!(!icons_visible(true, false, true, false, 200_000, 0));
        // работа со столом: курсор, активный стол, меню или переименование
        assert!(desktop_in_use(false, true, false, 0));
        assert!(desktop_in_use(false, true, false, 1999));
        assert!(!desktop_in_use(false, true, false, 2000));
        assert!(!desktop_in_use(false, true, false, 600_000));
        assert!(desktop_in_use(false, false, true, 600_000));
        assert!(desktop_in_use(true, false, false, 600_000));
        assert!(!desktop_in_use(false, false, false, 0));
        assert!(is_desktop_root("Progman") && is_desktop_root("WorkerW"));
        assert!(!is_desktop_root("Shell_TrayWnd") && !is_desktop_root("CabinetWClass"));
    }

    #[test]
    fn shared_tick_rules() {
        let none = Settings {
            taskbar_dim: false,
            taskbar_look_windows: TbLook::Normal,
            taskbar_look_desktop: TbLook::Normal,
            taskbar_hide_peek: false,
            desktop_icons_hide: false,
            ..Settings::default()
        };
        assert!(!tb_tick_needed(&none, true, false));
        let icons = Settings {
            desktop_icons_hide: true,
            ..none.clone()
        };
        assert!(tb_tick_needed(&icons, true, false));
        // пауза значки не останавливает
        assert!(tb_tick_needed(&icons, true, true));
        // монитор выключен - тика нет
        assert!(!tb_tick_needed(&icons, false, false));
        assert!(!tb_tick_needed(&Settings::default(), false, false));
        let dim = Settings {
            taskbar_dim: true,
            ..none.clone()
        };
        assert!(tb_tick_needed(&dim, true, false));
        assert!(!tb_tick_needed(&dim, true, true));
        let peek = Settings {
            taskbar_hide_peek: true,
            ..none
        };
        assert!(tb_tick_needed(&peek, true, true));
    }

    #[test]
    fn power_events() {
        assert_eq!(display_after(PowerEvent::Display(0)), Some(false));
        assert_eq!(display_after(PowerEvent::Display(1)), Some(true));
        // приглушённый монитор включён
        assert_eq!(display_after(PowerEvent::Display(2)), Some(true));
        assert_eq!(display_after(PowerEvent::Suspend), Some(false));
        assert_eq!(display_after(PowerEvent::Resume), None);
        for ev in [
            PowerEvent::Display(0),
            PowerEvent::Display(1),
            PowerEvent::Display(2),
            PowerEvent::Suspend,
            PowerEvent::Resume,
        ] {
            assert_eq!(PowerEvent::from_code(ev.code()), ev);
        }
    }

    #[test]
    fn idle_with_wraparound() {
        assert_eq!(idle_between(10_000, 4_000), 6_000);
        assert_eq!(idle_between(5, u32::MAX - 4), 10);
        // ввод «после» текущего времени (GetTickCount прочитан раньше ввода)
        assert_eq!(idle_between(4_000, 4_010), 0);
        assert_eq!(idle_between(0, 1 << 31), 0);
        assert_eq!(idle_between((1 << 31) - 1, 0), (1u64 << 31) - 1);
    }

    #[test]
    fn overlay_cover_geometry() {
        assert!(covers_screen(0, 0, 400, 300, 2880, 1800));
        assert!(!covers_screen(0, 0, 1, 1, 2880, 1800));
        assert!(!covers_screen(-500, 0, 0, 1800, 2880, 1800));
        assert!(covers_screen(2860, 1780, 3000, 2000, 2880, 1800));
        assert!(!covers_screen(2870, 0, 3000, 1800, 2880, 1800));
    }

    #[test]
    fn shell_and_tray_geometry() {
        assert!(is_shell_class("Windows.UI.Core.CoreWindow"));
        assert!(is_shell_class("TaskListThumbnailWnd"));
        assert!(!is_shell_class("Chrome_WidgetWin_1"));
        assert!(tray_on_screen(0, 1040, 1920, 1080, 1920, 1080));
        assert!(!tray_on_screen(0, 1078, 1920, 1080, 1920, 1080));
        assert!(!tray_on_screen(0, 1080, 1920, 1120, 1920, 1080));
        assert!(!tray_on_screen(-1900, 0, 0, 1080, 1920, 1080));
    }

    const INI_071: &str = "\u{feff}dim_after_s=30\r\ndim_level_pct=70\r\nblack_after_s=90\r\nfade_ms=500\r\n\
        exclude_fullscreen=0\r\nrespect_display_requests=1\r\nexclude_processes=vlc.exe\r\n\
        hotkey_blackout=Ctrl+Alt+K\r\nlog=1\r\ntaskbar_dim=0\r\ntaskbar_level_pct=40\r\ntray_icon=1\r\n\
        taskbar_look_windows=normal\r\ntaskbar_look_desktop=clear\r\ntaskbar_hide_peek=1\r\n\
        desktop_icons_hide=1\r\nlang=ru\r\n";

    #[test]
    fn ini_071_new_keys_default() {
        let s = parse_ini(INI_071);
        let d = Settings::default();
        assert_eq!((s.dim_after_s, s.black_after_s, s.fade_ms), (30, 90, 500));
        let new_only = Settings {
            dim_after_s: d.dim_after_s,
            dim_level_pct: d.dim_level_pct,
            black_after_s: d.black_after_s,
            fade_ms: d.fade_ms,
            exclude_fullscreen: d.exclude_fullscreen,
            respect_display_requests: d.respect_display_requests,
            exclude_processes: d.exclude_processes.clone(),
            hotkey: d.hotkey,
            log: d.log,
            taskbar_dim: d.taskbar_dim,
            taskbar_level_pct: d.taskbar_level_pct,
            tray_icon: d.tray_icon,
            taskbar_look_windows: d.taskbar_look_windows,
            taskbar_look_desktop: d.taskbar_look_desktop,
            taskbar_hide_peek: d.taskbar_hide_peek,
            desktop_icons_hide: d.desktop_icons_hide,
            lang: d.lang,
            ..s.clone()
        };
        assert_eq!(new_only, d);
        // новые функции выключены: времена - базовые, тик угла не нужен
        assert_eq!(effective(&s, true, 23 * 60 + 30), Times::from(&s));
        let quiet = Settings {
            taskbar_look_desktop: TbLook::Normal,
            taskbar_hide_peek: false,
            desktop_icons_hide: false,
            ..s
        };
        assert!(!tb_tick_needed(&quiet, true, false));
    }

    #[test]
    fn new_keys_garbage() {
        let d = Settings::default();
        let bad = "battery_times=2\r\nbattery_dim_after_s=0\r\nbattery_black_after_s=86401\r\n\
                   night=yes\r\nnight_from=24:00\r\nnight_to=7\r\nnight_dim_after_s=x\r\n\
                   night_black_after_s=-1\r\nnight_level_pct=0\r\nmouse_guard_px=1\r\n\
                   corner=middle\r\ncorner_hold_ms=99\r\nsound_keeps_on=on\r\nlock_on_black=true\r\n\
                   reddot_last=red\r\nblank_screens= , ,\r\n";
        assert_eq!(parse_ini(bad), d);
        assert_eq!(parse_ini("mouse_guard_px=2001"), d);
        assert_eq!(parse_ini("mouse_guard_px=9"), d);
        assert_eq!(parse_ini("corner_hold_ms=10001"), d);
        assert_eq!(d.corner_hold_ms, 500);
        // старый ключ секунд больше не читается
        assert_eq!(parse_ini("corner_hold_s=3"), d);
        assert_eq!(parse_ini("corner_hold_ms=100").corner_hold_ms, 100);
        assert_eq!(d.mouse_guard_px, 150);
        assert_eq!(parse_ini("night_from=12:60"), d);
        let s = parse_ini(
            "night_from= 1:05 \r\nnight_to=00:00\r\ncorner=TR\r\nreddot_last=On\r\n\
             blank_screens=\\\\.\\display2, Display3\r\n",
        );
        assert_eq!((s.night_from, s.night_to), (65, 0));
        assert_eq!(s.corner, Corner::TopRight);
        assert_eq!(s.reddot_last, Some(DotState::On));
        assert_eq!(s.blank_screens, vec!["DISPLAY2", "DISPLAY3"]);
        assert!(to_ini(&d).contains("\r\nnight_from=23:00\r\nnight_to=07:00\r\n"));
        assert!(to_ini(&d).contains("\r\nreddot_last=\r\n"));
        assert!(!to_ini(&d).contains('\u{2014}'));
        for c in Corner::ALL {
            let s = Settings {
                corner: c,
                ..d.clone()
            };
            assert_eq!(parse_ini(&to_ini(&s)), s);
        }
        for r in DotState::ALL {
            assert_eq!(DotState::parse(r.name()), Some(r));
        }
    }

    #[test]
    fn night_interval() {
        // через полночь 23:00-07:00
        let (f, t) = (23 * 60, 7 * 60);
        assert!(!in_night(f, t, 22 * 60 + 59));
        assert!(in_night(f, t, 23 * 60));
        assert!(in_night(f, t, 0));
        assert!(in_night(f, t, 6 * 60 + 59));
        assert!(!in_night(f, t, 7 * 60));
        // обычный 01:00-05:00
        let (f, t) = (60, 300);
        assert!(!in_night(f, t, 59));
        assert!(in_night(f, t, 60));
        assert!(in_night(f, t, 299));
        assert!(!in_night(f, t, 300));
        // from == to - ночи нет
        assert!(!in_night(600, 600, 600));
        assert!(!in_night(0, 0, 0));
    }

    #[test]
    fn effective_times() {
        let base = Settings::default();
        let b = Times::from(&base);
        assert_eq!(
            b,
            Times {
                dim_s: 45,
                black_s: 60,
                level_pct: 60
            }
        );
        // флаги выключены - база при любых входах
        assert_eq!(effective(&base, true, 0), b);
        assert_eq!(effective(&base, false, 23 * 60), b);
        let batt = Settings {
            battery_times: true,
            ..base.clone()
        };
        assert_eq!(effective(&batt, false, 0), b);
        assert_eq!(
            effective(&batt, true, 0),
            Times {
                dim_s: 20,
                black_s: 30,
                level_pct: 60
            }
        );
        let night = Settings {
            night: true,
            ..base.clone()
        };
        assert_eq!(effective(&night, true, 12 * 60), b);
        let n = Times {
            dim_s: 15,
            black_s: 25,
            level_pct: 85,
        };
        assert_eq!(effective(&night, false, 23 * 60), n);
        assert_eq!(effective(&night, false, 3 * 60), n);
        // оба: по каждому времени меньшее, уровень ночной
        let both = Settings {
            battery_times: true,
            battery_dim_after_s: 10,
            battery_black_after_s: 40,
            night: true,
            ..base.clone()
        };
        assert_eq!(
            effective(&both, true, 2 * 60),
            Times {
                dim_s: 10,
                black_s: 25,
                level_pct: 85
            }
        );
        assert_eq!(
            effective(&both, true, 12 * 60),
            Times {
                dim_s: 10,
                black_s: 40,
                level_pct: 60
            }
        );
        // ступени и уровень берутся из Times
        let t = effective(&night, false, 0);
        assert_eq!(pick_stage(t, &ctx(15)), Stage::Dim);
        assert_eq!(pick_stage(t, &ctx(25)), Stage::Black);
        assert_eq!(first_threshold_ms(t), 15_000);
        assert_eq!(target_alpha(t, Stage::Dim), 216);
    }

    #[test]
    fn stage_does_not_bounce_back() {
        use Stage::*;
        // кончилась ночь, ввода не было: оверлей остаётся
        assert_eq!(hold_stage(Black, None, false, false), Black);
        assert_eq!(hold_stage(Black, Dim, false, false), Black);
        assert_eq!(hold_stage(Dim, None, false, false), Dim);
        // вперёд - как обычно
        assert_eq!(hold_stage(Dim, Black, false, false), Black);
        assert_eq!(hold_stage(None, Dim, false, false), Dim);
        // ввод и пауза снимают
        assert_eq!(hold_stage(Black, None, false, true), None);
        assert_eq!(hold_stage(Black, None, true, false), None);
    }

    #[test]
    fn mouse_guard_rules() {
        use Nudge::*;
        // ввода не было
        assert_eq!(mouse_nudge(false, true, true, 999, 10), Ignore);
        // клавиатура, тачпад, касание: тик сменился без события мыши
        assert_eq!(mouse_nudge(true, false, false, 0, 10), Wake);
        // кнопка или колесо
        assert_eq!(mouse_nudge(true, true, true, 0, 10), Wake);
        // только движение
        assert_eq!(mouse_nudge(true, true, false, 9, 10), Ignore);
        assert_eq!(mouse_nudge(true, true, false, 10, 10), Wake);
        // накопление и обнуление после 1500 мс без движения
        assert_eq!(guard_add(0, 0, 10_000, 3), 3);
        assert_eq!(guard_add(3, 10_000, 11_499, 4), 7);
        assert_eq!(guard_add(7, 10_000, 11_500, 4), 4);
        assert_eq!(guard_add(u32::MAX, 10_000, 10_001, 5), u32::MAX);
    }

    #[test]
    fn sound_hold() {
        assert!(!sound_recent(100_000, 0, SOUND_HOLD_MS));
        assert!(!sound_recent(5_000, 0, SOUND_HOLD_MS));
        assert!(sound_recent(100_000, 100_000, SOUND_HOLD_MS));
        assert!(sound_recent(114_999, 100_000, SOUND_HOLD_MS));
        assert!(!sound_recent(115_000, 100_000, SOUND_HOLD_MS));
    }

    #[test]
    fn lock_rules() {
        assert!(lock_due(true, Stage::Black, 255, false, false, true));
        assert!(!lock_due(false, Stage::Black, 255, false, false, true));
        assert!(!lock_due(true, Stage::Black, 254, false, false, true));
        assert!(!lock_due(true, Stage::Dim, 255, false, false, true));
        assert!(!lock_due(true, Stage::Black, 255, true, false, true));
        // все экраны гаснут: ручное гашение тоже блокирует
        assert!(lock_due(true, Stage::Black, 255, false, true, true));
        // гаснут не все: только по простою
        assert!(lock_due(true, Stage::Black, 255, false, false, false));
        assert!(!lock_due(true, Stage::Black, 255, false, true, false));
    }

    #[test]
    fn keyboard_after_mouse() {
        assert!(!input_after_mouse(10_000, 10_000));
        assert!(!input_after_mouse(10_050, 10_000));
        assert!(input_after_mouse(10_051, 10_000));
        // мышь «позже» ввода - ввод от мыши
        assert!(!input_after_mouse(10_000, 10_020));
        assert!(input_after_mouse(40, u32::MAX - 20));
    }

    fn mon(name: &str, l: i32, t: i32, r: i32, b: i32, primary: bool) -> Monitor {
        Monitor {
            name: name.into(),
            rect: Rect { l, t, r, b },
            primary,
        }
    }

    fn rc(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect { l, t, r, b }
    }

    #[test]
    fn overlay_geometry() {
        // один монитор: как в 0.7.1
        let one = [mon("DISPLAY1", 0, 0, 2880, 1800, true)];
        let l = overlay_layout(&one, &[]);
        assert_eq!(l.bounds, rc(0, 0, 2880, 1800));
        assert_eq!((l.region, l.all), (None, true));
        assert_eq!(overlay_layout(&one, &["DISPLAY1".into()]).region, None);
        let two = [
            mon("DISPLAY1", 0, 0, 1920, 1080, true),
            mon("DISPLAY2", 1920, 0, 4480, 1440, false),
        ];
        // пусто - только основной
        let l = overlay_layout(&two, &[]);
        assert_eq!(l.bounds, rc(0, 0, 1920, 1080));
        assert_eq!((l.region, l.all), (None, false));
        assert_eq!(l.blanked, vec![rc(0, 0, 1920, 1080)]);
        // только второй
        let l = overlay_layout(&two, &["display2".into()]);
        assert_eq!(l.bounds, rc(1920, 0, 4480, 1440));
        assert_eq!((l.region, l.all), (None, false));
        // оба - виртуальный экран без региона
        let l = overlay_layout(&two, &["DISPLAY1".into(), "DISPLAY2".into()]);
        assert_eq!(l.bounds, rc(0, 0, 4480, 1440));
        assert_eq!((l.region, l.all), (None, true));
        // перечисленный не подключён - только основной
        let l = overlay_layout(&two, &["DISPLAY7".into()]);
        assert_eq!(l.bounds, rc(0, 0, 1920, 1080));
        // монитор слева от основного: отрицательные координаты
        let left = [
            mon("DISPLAY1", 0, 0, 1920, 1080, true),
            mon("DISPLAY2", -1280, -200, 0, 824, false),
        ];
        let l = overlay_layout(&left, &["DISPLAY2".into()]);
        assert_eq!(l.bounds, rc(-1280, -200, 0, 824));
        assert_eq!(l.region, None);
        // три, гасятся два: регион в координатах окна
        let three = [
            mon("DISPLAY1", 0, 0, 1920, 1080, true),
            mon("DISPLAY2", -1280, -200, 0, 824, false),
            mon("DISPLAY3", 1920, 0, 3840, 1080, false),
        ];
        let l = overlay_layout(&three, &["DISPLAY1".into(), "DISPLAY2".into()]);
        assert_eq!(l.bounds, rc(-1280, -200, 1920, 1080));
        assert_eq!(
            l.region,
            Some(vec![rc(1280, 200, 3200, 1280), rc(0, 0, 1280, 1024)])
        );
        assert!(!l.all);
        assert_eq!(screen_name(r"\\.\DISPLAY2"), "DISPLAY2");
        assert!(rc(0, 0, 10, 10).contains(9, 0) && !rc(0, 0, 10, 10).contains(10, 5));
    }

    #[test]
    fn small_sort() {
        let mut v = vec![5, 1, 4, 1, 3];
        sort_small(&mut v, |a, b| a < b);
        assert_eq!(v, [1, 1, 3, 4, 5]);
        let mut e: Vec<u8> = Vec::new();
        sort_small(&mut e, |a, b| a < b);
        assert!(e.is_empty());
    }

    #[test]
    fn screen_buttons() {
        let scr = screen_list(&[
            mon("DISPLAY1", 0, 0, 1920, 1080, true),
            mon("DISPLAY2", 1920, 0, 4480, 1440, false),
        ]);
        let none: Vec<String> = Vec::new();
        // пусто - выбран основной
        assert_eq!(screens_on(&none, &scr), [true, false]);
        assert_eq!(screens_on(&["DISPLAY9".into()], &scr), [true, false]);
        // последний выбранный снять нельзя
        assert_eq!(toggle_screen(&none, &scr, 0), None);
        let both = toggle_screen(&none, &scr, 1).unwrap();
        assert_eq!(both, ["DISPLAY1", "DISPLAY2"]);
        let second = toggle_screen(&both, &scr, 0).unwrap();
        assert_eq!(second, ["DISPLAY2"]);
        assert_eq!(screens_on(&second, &scr), [false, true]);
        assert_eq!(toggle_screen(&second, &scr, 1), None);
        // обратно к одному основному - пустой список
        assert_eq!(toggle_screen(&both, &scr, 1).unwrap(), none);
        assert_eq!(toggle_screen(&none, &scr, 5), None);
    }

    #[test]
    fn screens_order() {
        let mons = [
            mon("DISPLAY3", 1920, 0, 4480, 1440, false),
            mon("DISPLAY2", -1280, 0, 0, 1024, false),
            mon("DISPLAY1", 0, 0, 1920, 1080, true),
        ];
        let v = screen_list(&mons);
        let names: Vec<&str> = v.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["DISPLAY1", "DISPLAY2", "DISPLAY3"]);
        assert_eq!((v[0].w, v[0].h, v[0].primary), (1920, 1080, true));
        assert_eq!((v[2].w, v[2].h, v[2].primary), (2560, 1440, false));
    }

    #[test]
    fn corner_detection() {
        let m = rc(0, 0, 1920, 1080);
        assert!(in_corner(Corner::TopLeft, 0, 0, m));
        assert!(in_corner(Corner::TopLeft, 2, 2, m));
        assert!(!in_corner(Corner::TopLeft, 3, 0, m));
        assert!(in_corner(Corner::TopRight, 1919, 0, m));
        assert!(in_corner(Corner::TopRight, 1917, 2, m));
        assert!(!in_corner(Corner::TopRight, 1916, 0, m));
        assert!(in_corner(Corner::BottomRight, 1919, 1079, m));
        assert!(in_corner(Corner::BottomLeft, 0, 1077, m));
        assert!(!in_corner(Corner::BottomLeft, 0, 1076, m));
        assert!(!in_corner(Corner::None, 0, 0, m));
        // монитор слева от основного
        let l = rc(-1280, 0, 0, 1024);
        assert!(in_corner(Corner::TopRight, -1, 0, l));
        assert!(!in_corner(Corner::TopRight, 0, 0, l));
    }

    #[test]
    fn corner_hold_wait() {
        // 500 мс при тике 150: курсор найден в углу в среднем через 75 мс после входа,
        // срабатывание на третьем тике после этого (450 >= 500 - 75)
        let w = corner_wait_ms(500);
        assert_eq!(w, 425);
        let mut c = CornerHold::default();
        assert!(!c.step(true, false, 0, w));
        assert!(!c.step(true, false, 300, w));
        assert!(c.step(true, false, 450, w));
        // 100 мс - на тике, где курсор найден
        assert_eq!(corner_wait_ms(100), 25);
        assert_eq!(corner_wait_ms(10_000), 9_925);
    }

    #[test]
    fn corner_hold_machine() {
        let hold = 1000;
        let mut c = CornerHold::default();
        assert!(!c.step(true, false, 10_000, hold));
        assert!(!c.step(true, false, 10_999, hold));
        assert!(c.step(true, false, 11_000, hold));
        // один раз: дальше в углу - ждать
        assert!(!c.step(true, false, 20_000, hold));
        // вышел и вернулся - снова отсчёт
        assert!(!c.step(false, false, 20_100, hold));
        assert!(!c.step(true, false, 20_200, hold));
        assert!(c.step(true, false, 21_200, hold));
        // кнопка зажата (перетаскивание) в углу: удержание израсходовано до выхода
        let mut c = CornerHold::default();
        assert!(!c.step(true, false, 0, hold));
        assert!(!c.step(true, true, 900, hold));
        assert!(!c.step(true, false, 5_000, hold));
        assert!(!c.step(false, false, 5_100, hold));
        assert!(!c.step(true, false, 5_200, hold));
        assert!(c.step(true, false, 6_200, hold));
        // курсор стоял в углу во время гашения: после пробуждения не гасит снова
        let mut c = CornerHold::default();
        assert!(c.step(true, false, 1_000, hold) || c.step(true, false, 2_000, hold));
        assert!(!c.step(true, true, 3_000, hold));
        assert!(!c.step(true, false, 60_000, hold));
        let mut c = CornerHold::default();
        assert!(!c.step(true, true, 0, hold));
        assert!(!c.step(true, false, 10_000, hold));
        // выход из угла на один тик прерывает удержание
        let mut c = CornerHold::default();
        assert!(!c.step(true, false, 0, hold));
        assert!(!c.step(false, false, 500, hold));
        assert!(!c.step(true, false, 600, hold));
        assert!(!c.step(true, false, 1_500, hold));
        assert!(c.step(true, false, 1_600, hold));
    }

    #[test]
    fn shared_tick_corner() {
        let none = Settings {
            taskbar_dim: false,
            taskbar_look_windows: TbLook::Normal,
            taskbar_look_desktop: TbLook::Normal,
            ..Settings::default()
        };
        assert!(!tb_tick_needed(&none, true, false));
        let corner = Settings {
            corner: Corner::TopRight,
            ..none
        };
        assert!(tb_tick_needed(&corner, true, false));
        // углу работа панели не нужна
        assert!(!tb_work_needed(&corner, true, false));
        // пауза и выключенный монитор - угол не опрашивается
        assert!(!tb_tick_needed(&corner, true, true));
        assert!(!tb_tick_needed(&corner, false, false));
    }

    #[test]
    fn hhmm_format() {
        assert_eq!(parse_hhmm("23:00"), Some(1380));
        assert_eq!(parse_hhmm("00:00"), Some(0));
        assert_eq!(parse_hhmm("23:59"), Some(1439));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("7"), None);
        assert_eq!(parse_hhmm("ab:cd"), None);
        assert_eq!(hhmm_text(420), "07:00");
        assert_eq!(hhmm_text(1439), "23:59");
    }
}
