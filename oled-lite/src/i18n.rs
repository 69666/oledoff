//! Язык интерфейса: ключ ini `lang`, выбор для `auto` и таблица строк RU/EN/ZH.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Ru,
    En,
    Zh,
}

/// Значение ключа `lang`: `auto` выбирает язык по интерфейсу Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LangPref {
    Auto,
    Ru,
    En,
    Zh,
}

impl LangPref {
    pub fn name(self) -> &'static str {
        match self {
            LangPref::Auto => "auto",
            LangPref::Ru => "ru",
            LangPref::En => "en",
            LangPref::Zh => "zh",
        }
    }

    pub fn parse(v: &str) -> Option<LangPref> {
        match v.trim().to_lowercase().as_str() {
            "auto" => Some(LangPref::Auto),
            "ru" => Some(LangPref::Ru),
            "en" => Some(LangPref::En),
            "zh" => Some(LangPref::Zh),
            _ => None,
        }
    }
}

/// Язык по LANGID интерфейса Windows: русский (primary 0x19), китайский (0x04, любой
/// подъязык - строки упрощённые) либо английский.
pub fn lang_for_auto(langid: u16) -> Lang {
    match langid & 0x3ff {
        0x19 => Lang::Ru,
        0x04 => Lang::Zh,
        _ => Lang::En,
    }
}

pub fn resolve(pref: LangPref, langid: u16) -> Lang {
    match pref {
        LangPref::Auto => lang_for_auto(langid),
        LangPref::Ru => Lang::Ru,
        LangPref::En => Lang::En,
        LangPref::Zh => Lang::Zh,
    }
}

macro_rules! strings {
    ($($id:ident: $ru:literal, $en:literal, $zh:literal;)*) => {
        #[derive(Clone, Copy)]
        pub enum S { $($id),* }
        /// Строки каждого языка подряд, каждая с \0 в конце: таблица из (указатель, длина)
        /// весила бы 48 байт на строку.
        const TEXT: [&str; 3] = [
            concat!($($ru, "\0"),*),
            concat!($($en, "\0"),*),
            concat!($($zh, "\0"),*),
        ];
    };
}

strings! {
    Title: "Настройки OledOff", "OledOff settings", "OledOff 设置";
    UnitSec: "с", "s", "秒";
    UnitMs: "мс", "ms", "毫秒";
    UnitMin: "мин", "min", "分钟";
    UnitPx: "точек", "px", "像素";
    BlackNow: "Погасить сейчас", "Black out now", "立即黑屏";
    Autostart: "Запускать вместе с Windows", "Start with Windows", "开机启动";
    Pause: "Пауза", "Pause", "暂停";
    TipPaused: "OledOff: пауза", "OledOff: paused", "OledOff：已暂停";
    MenuSettings: "Настройки", "Settings", "设置";
    MenuExit: "Выход", "Exit", "退出";

    SecScreen: "Гашение", "Screen off", "关屏";
    SecBattery: "Батарея и ночь", "Battery & night", "电池与夜间";
    SecMouse: "Мышь и углы", "Mouse & corners", "鼠标与角落";
    SecKeep: "Не гасить", "Keep awake", "保持亮屏";
    SecPanel: "Панель и стол", "Taskbar", "任务栏与桌面";
    SecDot: "Красная точка", "Red dot", "红点";
    SecApp: "Программа", "App", "程序";
    TitleScreen: "Гашение экрана", "Screen off", "关闭屏幕";
    TitleKeep: "Не гасить экран", "Keep the screen on", "保持屏幕常亮";
    TitlePanel: "Панель задач и рабочий стол", "Taskbar and desktop", "任务栏和桌面";
    TitleDot: "Красная точка на крышке", "Red dot on the lid", "盖子上的红点";
    SubScreen: "Время идёт с момента, когда вы перестали трогать мышь и клавиатуру.",
        "The timer starts when you stop touching the mouse and keyboard.",
        "从您停止操作鼠标和键盘时开始计时。";
    SubBattery: "Если совпали ночь и батарея, действует меньшее время.",
        "If night and battery apply together, the shorter time is used.",
        "夜间与电池同时生效时，采用较短的时间。";
    SubKeep: "Экран не гаснет, пока верно хотя бы одно условие.",
        "The screen stays on while at least one condition is true.",
        "只要满足任一条件，屏幕就不会熄灭。";

    BtnNow: "Погасить", "Black out", "熄屏";
    DimAfter: "Затемнить через", "Dim after", "变暗前等待";
    DescDim: "экран темнеет, но остаётся виден", "the screen darkens but stays visible",
        "屏幕变暗，但仍可看见";
    BlackAfter: "Погасить через", "Turn off after", "黑屏前等待";
    DescBlack: "экран становится чёрным; отсчёт тоже от начала простоя",
        "the screen goes black; also counted from the start of idle",
        "屏幕变黑；同样从空闲开始计时";
    Dimming: "Затемнение", "Dimming level", "变暗程度";
    Fade: "Плавный переход", "Smooth fade", "渐变时长";
    DescFade: "за сколько экран темнеет и гаснет", "how long dimming and turning off take",
        "变暗和熄灭所用的时间";
    LockOn: "Блокировать компьютер при гашении", "Lock the computer when the screen goes black",
        "熄屏时锁定电脑";
    DescLock: "экран выключится; чтобы вернуться, понадобится пароль или отпечаток",
        "the display turns off; a password or fingerprint is needed to return",
        "屏幕会关闭；返回时需要输入密码或验证指纹";
    DescLockMulti: "вручную блокирует, только когда гасятся все экраны",
        "manual blackout locks only when all screens go black",
        "手动熄屏仅在所有屏幕都熄灭时才会锁定";
    Screens: "Какие экраны гасить", "Screens to turn off", "要熄灭的屏幕";
    DescScreens: "найдено экранов: ", "screens found: ", "检测到的屏幕数：";
    ScrMain: "основной", "main", "主屏";

    GrpBattery: "От батареи", "On battery", "使用电池时";
    BatOn: "Свои времена от батареи", "Separate times on battery", "使用电池时采用单独时间";
    DescBat: "без зарядки экран гаснет раньше", "without charging the screen turns off sooner",
        "未充电时屏幕更早熄灭";
    GrpNight: "Ночью", "At night", "夜间";
    NightOn: "Ночной режим", "Night mode", "夜间模式";
    DescNight: "ночью экран темнеет сильнее и гаснет раньше",
        "at night the screen dims more and turns off sooner", "夜间屏幕变暗更多，且更早熄灭";
    NightSpan: "Ночь длится", "Night lasts", "夜间时段";
    NightFrom: "с", "from", "从";
    NightTo: "до", "to", "到";
    NightDimming: "Затемнение ночью", "Night dimming", "夜间变暗程度";

    Guard: "Не будить экран от случайного толчка", "Ignore accidental mouse bumps",
        "忽略鼠标的意外触碰";
    DescGuard: "погашенный экран проснётся, когда мышь сдвинется дальше порога; клавиши и щелчки будят сразу",
        "a dark screen wakes only when the mouse moves past the threshold; keys and clicks wake it at once",
        "屏幕熄灭后，鼠标移动超过阈值才会唤醒；按键和点击会立即唤醒";
    GuardPx: "Порог движения", "Movement threshold", "移动阈值";
    CornerOn: "Гасить экран, отведя мышь в угол", "Turn off by moving the mouse to a corner",
        "将鼠标移到屏幕角落以熄屏";
    CornerWhich: "Какой угол", "Which corner", "哪个角落";
    CornerTl: "левый верхний", "top left", "左上角";
    CornerTr: "правый верхний", "top right", "右上角";
    CornerBl: "левый нижний", "bottom left", "左下角";
    CornerBr: "правый нижний", "bottom right", "右下角";
    CornerHold: "Держать мышь в углу", "Hold the mouse in the corner", "在角落停留";
    DescHold: "чтобы экран не гас от случайного заезда", "so the screen does not turn off by accident",
        "避免因误碰而熄屏";

    Full: "Окно развёрнуто во весь экран", "A window is full screen", "有窗口全屏显示";
    DescFull: "игры, презентации, кино", "games, presentations, movies", "游戏、演示文稿、电影";
    Video: "Идёт видео", "Video is playing", "正在播放视频";
    DescVideo: "плеер или браузер просит Windows не выключать экран",
        "a player or browser asks Windows to keep the screen on",
        "播放器或浏览器要求 Windows 保持屏幕常亮";
    Sound: "Идёт звонок или играет звук", "A call or sound is playing", "正在通话或播放声音";
    DescSound: "Zoom, Teams, музыка: пока компьютер издаёт звук",
        "Zoom, Teams, music: while the computer makes sound", "Zoom、Teams、音乐：电脑发出声音时";
    GrpApps: "Работаю в программе из списка", "Working in a listed program", "正在使用列表中的程序";
    ListEmpty: "Список пуст. Выберите запущенную программу ниже.",
        "The list is empty. Pick a running program below.", "列表为空。请在下方选择正在运行的程序。";
    GrpRunning: "Запущенные программы", "Running programs", "正在运行的程序";
    RunNone: "Других запущенных программ нет.", "No other running programs.",
        "没有其他正在运行的程序。";
    RowAdd: "+ добавить", "+ add", "+ 添加";
    RowDel: "× убрать", "× remove", "× 移除";

    TbOn: "Затемнять панель задач", "Dim the taskbar", "调暗任务栏";
    DescTb: "светлеет, когда мышь над ней", "brightens when the mouse is over it",
        "鼠标移到上面时恢复明亮";
    TbLevel: "Затемнение панели", "Taskbar dimming", "任务栏变暗程度";
    LookWin: "Панель, когда открыты окна", "Taskbar with open windows", "有打开的窗口时的任务栏";
    LookDesk: "Панель на пустом столе", "Taskbar on an empty desktop", "桌面无窗口时的任务栏";
    LookNormal: "обычная", "normal", "正常";
    LookBlack: "чёрная", "black", "黑色";
    LookClear: "прозрачная", "clear", "透明";
    LookBlur: "размытая", "blurred", "模糊";
    HidePeek: "Убрать полоску «Свернуть все окна»", "Hide the “Show desktop” strip",
        "隐藏“显示桌面”按钮";
    DescPeek: "узкая полоска в правом углу панели", "the narrow strip at the right end of the taskbar",
        "任务栏右端的窄条";
    HideIcons: "Прятать значки рабочего стола", "Hide desktop icons", "隐藏桌面图标";
    DescIcons: "видны, пока мышь над столом; прячутся через 2 с",
        "visible while the mouse is over the desktop; hidden after 2 s",
        "鼠标在桌面上时显示；2 秒后隐藏";

    RdNow: "Сейчас точка", "Dot state", "红点当前状态";
    DescRdNow: "по последней команде из этого окна", "by the last command from this window",
        "根据本窗口最后发出的命令";
    RdIsOff: "погашена", "off", "已熄灭";
    RdIsOn: "горит", "on", "亮着";
    RdIsBlink: "мигает", "blinking", "闪烁中";
    RdIsUnknown: "неизвестно", "unknown", "未知";
    RdSwitch: "Переключить", "Switch", "切换";
    DescRdSwitch: "кнопки со щитом спросят разрешение Windows",
        "buttons with a shield ask Windows for permission", "带盾牌的按钮会请求 Windows 授权";
    RdOff: "Погасить", "Off", "关闭";
    RdOn: "Включить", "On", "开启";
    RdBlink: "Мигание", "Blink", "闪烁";
    RdStart: "Гасить при старте Windows", "Turn off at Windows startup", "Windows 启动时关闭";
    RdWake: "Гасить после сна", "Turn off after sleep", "睡眠唤醒后关闭";
    RdSent: "Команда отправлена", "Command sent", "命令已发送";
    RdDenied: "Windows не дала разрешение", "Windows did not grant permission", "Windows 未授予权限";
    RdFailed: "Не удалось запустить команду", "Could not run the command", "无法运行命令";
    RdTaskDone: "Задача планировщика обновлена", "Scheduled task updated", "计划任务已更新";
    RdTaskFail: "Задача планировщика не изменилась", "Scheduled task was not changed", "计划任务未更改";

    TrayIcon: "Показывать значок возле часов", "Show an icon near the clock", "在时钟旁显示图标";
    DescTray: "без значка настройки открываются повторным запуском программы",
        "without the icon, settings open by launching the program again",
        "不显示图标时，再次运行程序即可打开设置";
    DescPause: "программа работает, но экран не гасит",
        "the program runs but does not turn the screen off", "程序在运行，但不会熄屏";
    LangLbl: "Язык", "Language", "语言";
    HotkeyLbl: "Клавиши «Погасить»", "“Black out” keys", "“熄屏”快捷键";
    DescHotkey: "щёлкните поле и нажмите новое сочетание",
        "click the field and press a new combination", "点击输入框并按下新的组合键";
    HkPress: "нажмите сочетание", "press a combination", "请按下组合键";
    HkOff: "выключено", "off", "已关闭";
    GrpAbout: "О программе", "About", "关于";
    DescAbout: "бережёт OLED-экран: гасит его при простое",
        "protects an OLED screen: turns it off when idle", "保护 OLED 屏幕：空闲时将其熄灭";

    BaseHint: "Изменения применяются сразу", "Changes apply immediately", "更改立即生效";
    HotkeyReserved: "Это сочетание занято Windows", "Windows uses this combination", "此组合键已被 Windows 占用";
    HotkeyNeedMod: "Нужен Ctrl или Alt и буква, цифра или F1-F24", "Use Ctrl or Alt with a letter, digit or F-key", "请用 Ctrl 或 Alt 加字母、数字或 F 键";
    TimeFormat: "Время вводится как 23:00", "Enter the time as 23:00", "时间格式为 23:00";
    HotkeyTaken: "Сочетание занято другой программой. Выберите другое",
        "This shortcut is taken by another app. Choose another",
        "此快捷键已被其他程序占用，请另选一个";
    EarlyBlack: "Экран погаснет раньше, чем затемнится: затемнения не будет",
        "The screen turns off before it dims: no dimming", "屏幕会在变暗之前黑屏，不会变暗";
    MonOffIn: "Windows выключит монитор через ", "Windows turns the monitor off in ",
        "Windows 关闭显示器的时间：";
    MonOwnTimer: "Windows выключит монитор по своему таймеру",
        "Windows turns the monitor off on its own timer", "Windows 按自己的计时关闭显示器";
    MonNever: "Windows не выключает монитор", "Windows doesn't turn the monitor off",
        "Windows 不会关闭显示器";
    ResetBtn: "Сбросить настройки", "Reset settings", "重置设置";
    ResetAsk: "Вернуть всё к исходному?", "Restore everything to defaults?", "全部恢复为默认设置？";
    Yes: "Да", "Yes", "是";
    No: "Нет", "No", "否";

    TipGuard: "Если мышь задели случайно (стол качнулся, коснулись рукой), экран не включится. Клавиши, щелчки и колесо будят экран сразу.",
        "If the mouse is bumped by accident (a shaking desk, a touch), the screen stays dark. Keys, clicks and the wheel wake it at once.",
        "如果鼠标被意外碰到（桌子晃动、手碰到），屏幕不会亮起。按键、点击和滚轮会立即唤醒屏幕。";
    TipGuardPx: "Сколько точек мышь должна пройти, чтобы разбудить экран. Чем больше число, тем спокойнее экран.",
        "How many pixels the mouse must travel to wake the screen. The larger the number, the calmer the screen.",
        "鼠标需要移动多少像素才能唤醒屏幕。数值越大，屏幕越不容易被唤醒。";
    TipCornerOn: "Подведите мышь в выбранный угол экрана и подержите: экран погаснет.",
        "Move the mouse to the chosen screen corner and hold it there: the screen turns off.",
        "将鼠标移到所选的屏幕角落并停留：屏幕随即熄灭。";
    TipCorner: "Угол считается на том экране, где сейчас мышь.",
        "The corner is taken on the screen where the mouse is now.", "角落以鼠标当前所在的屏幕为准。";
    TipHold: "Сколько секунд мышь должна стоять в углу, прежде чем экран погаснет.",
        "How many seconds the mouse must stay in the corner before the screen turns off.",
        "鼠标需要在角落停留多少秒，屏幕才会熄灭。";
    TipLock: "После гашения Windows заблокирует компьютер и выключит монитор. Вернуться можно по паролю, PIN-коду или отпечатку.",
        "After turning off, Windows locks the computer and switches the monitor off. A password, PIN or fingerprint is needed to return.",
        "熄屏后，Windows 会锁定电脑并关闭显示器。返回时需要输入密码、PIN 码或指纹。";
    TipVideo: "Плеер или браузер, который показывает видео, просит Windows не выключать экран. Пока так, OledOff тоже не гасит.",
        "A player or browser showing video asks Windows to keep the screen on. While that is so, OledOff does not turn it off either.",
        "播放视频的播放器或浏览器会要求 Windows 保持屏幕常亮。在此期间，OledOff 也不会熄屏。";
    TipSound: "OledOff слушает только громкость звука на выходе и микрофоне, сам звук не записывается. Экран не гаснет ещё 15 секунд после последнего звука.",
        "OledOff only reads the sound level on the output and the microphone; the sound itself is not recorded. The screen stays on for 15 more seconds after the last sound.",
        "OledOff 只读取输出和麦克风的音量大小，不会录制声音。最后一次出声后，屏幕还会保持常亮 15 秒。";
}

pub fn tr(l: Lang, s: S) -> &'static str {
    // начала строк в TEXT, считаются один раз
    static STARTS: std::sync::OnceLock<[Vec<u32>; 3]> = std::sync::OnceLock::new();
    let st = STARTS.get_or_init(|| {
        TEXT.map(|t| {
            std::iter::once(0)
                .chain(
                    t.bytes()
                        .enumerate()
                        .filter(|b| b.1 == 0)
                        .map(|b| b.0 as u32 + 1),
                )
                .collect()
        })
    });
    let (k, i) = (l as usize, s as usize);
    &TEXT[k][st[k][i] as usize..st[k][i + 1] as usize - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Все строки по номеру: (ru, en, zh).
    fn table() -> Vec<(&'static str, &'static str, &'static str)> {
        let n = TEXT[0].bytes().filter(|&b| b == 0).count();
        assert!(TEXT
            .iter()
            .all(|t| t.bytes().filter(|&b| b == 0).count() == n));
        let col = |k: usize| TEXT[k].split_terminator('\0').collect::<Vec<_>>();
        let (ru, en, zh) = (col(0), col(1), col(2));
        (0..n).map(|i| (ru[i], en[i], zh[i])).collect()
    }

    #[test]
    fn lang_key_parsing() {
        assert_eq!(LangPref::parse("auto"), Some(LangPref::Auto));
        assert_eq!(LangPref::parse(" RU "), Some(LangPref::Ru));
        assert_eq!(LangPref::parse("en"), Some(LangPref::En));
        assert_eq!(LangPref::parse("ZH"), Some(LangPref::Zh));
        assert_eq!(LangPref::parse("de"), None);
        assert_eq!(LangPref::parse(""), None);
        for p in [LangPref::Auto, LangPref::Ru, LangPref::En, LangPref::Zh] {
            assert_eq!(LangPref::parse(p.name()), Some(p));
        }
    }

    #[test]
    fn auto_language_by_langid() {
        assert_eq!(lang_for_auto(0x0419), Lang::Ru);
        assert_eq!(lang_for_auto(0x0409), Lang::En);
        assert_eq!(lang_for_auto(0x0809), Lang::En);
        assert_eq!(lang_for_auto(0x0422), Lang::En);
        assert_eq!(lang_for_auto(0x0407), Lang::En);
        assert_eq!(lang_for_auto(0x0804), Lang::Zh);
        assert_eq!(lang_for_auto(0x0404), Lang::Zh);
        assert_eq!(lang_for_auto(0x0c04), Lang::Zh);
        assert_eq!(resolve(LangPref::Auto, 0x0419), Lang::Ru);
        assert_eq!(resolve(LangPref::Auto, 0x0804), Lang::Zh);
        assert_eq!(resolve(LangPref::En, 0x0419), Lang::En);
        assert_eq!(resolve(LangPref::Ru, 0x0409), Lang::Ru);
        assert_eq!(resolve(LangPref::Zh, 0x0419), Lang::Zh);
    }

    #[test]
    fn string_table_complete() {
        let cyr = |s: &str| s.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c));
        let han = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        for (i, (ru, en, zh)) in table().into_iter().enumerate() {
            assert!(
                !ru.is_empty() && !en.is_empty() && !zh.is_empty(),
                "пустая строка #{i}"
            );
            assert!(
                cyr(ru) || ru.starts_with("OledOff"),
                "RU без кириллицы: {ru}"
            );
            assert!(!cyr(en), "кириллица в EN: {en}");
            assert!(han(zh) && !cyr(zh), "ZH без иероглифов: {zh}");
        }
        assert_eq!(tr(Lang::En, S::BlackNow), "Black out now");
        assert_eq!(tr(Lang::Zh, S::MenuExit), "退出");
        assert_eq!(
            tr(Lang::Ru, S::RdTaskFail),
            table()[S::RdTaskFail as usize].0
        );
    }

    #[test]
    fn no_long_dash() {
        for (ru, en, zh) in table() {
            for s in [ru, en, zh] {
                assert!(!s.contains(['\u{2014}', '\u{2013}']), "тире: {s}");
            }
        }
    }
}
