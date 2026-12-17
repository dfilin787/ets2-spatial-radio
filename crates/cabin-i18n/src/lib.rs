//! EN/RU localization for the Cabin Radio launcher.

/// Supported interface languages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
        }
    }

    pub fn toggle(self) -> Lang {
        match self {
            Lang::En => Lang::Ru,
            Lang::Ru => Lang::En,
        }
    }

    pub fn from_code(s: &str) -> Lang {
        match s {
            "ru" => Lang::Ru,
            _ => Lang::En,
        }
    }
}

/// Static UI string keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum K {
    Subtitle,
    Game,
    GameEts2,
    GameAts,
    SectionSound,
    SectionLaunch,
    PresetPremium,
    PresetWarm,
    PresetStock,
    PresetSpatial,
    SumPremium,
    SumWarm,
    SumStock,
    SumSpatial,
    LabelIntensity,
    LabelRear,
    LabelPosition,
    PosLeft,
    PosCenter,
    PosRight,
    BtnAttach,
    BtnSteam,
    BtnPluginInstall,
    BtnPluginRemove,
    BtnOpenLog,
    LangSwitch,
    Footer,
}

/// Translate a static key.
pub fn t(lang: Lang, k: K) -> &'static str {
    match (lang, k) {
        (_, K::Subtitle) => "",
        (Lang::En, K::Game) => "Game",
        (Lang::Ru, K::Game) => "Игра",
        (Lang::En, K::GameEts2) => "Euro Truck Simulator 2",
        (Lang::Ru, K::GameEts2) => "Euro Truck Simulator 2",
        (Lang::En, K::GameAts) => "American Truck Simulator",
        (Lang::Ru, K::GameAts) => "American Truck Simulator",
        (Lang::En, K::SectionSound) => "Sound",
        (Lang::Ru, K::SectionSound) => "Звук",
        (Lang::En, K::SectionLaunch) => "Launch",
        (Lang::Ru, K::SectionLaunch) => "Запуск",
        (Lang::En, K::PresetPremium) => "Premium",
        (Lang::Ru, K::PresetPremium) => "Премиум",
        (Lang::En, K::PresetWarm) => "Warm",
        (Lang::Ru, K::PresetWarm) => "Тёплый",
        (Lang::En, K::PresetStock) => "Stock Radio",
        (Lang::Ru, K::PresetStock) => "Штатное радио",
        (Lang::En, K::PresetSpatial) => "Spatial",
        (Lang::Ru, K::PresetSpatial) => "Пространство",
        (Lang::En, K::SumPremium) => {
            "Balanced 4.1 cabin: crisp front speakers, rear sleeper speakers and under-seat bass."
        }
        (Lang::Ru, K::SumPremium) => {
            "Сбалансированная кабина 4.1: чёткие передние, задние динамики и бас под сиденьем."
        }
        (Lang::En, K::SumWarm) => {
            "Rich late-night cruiser: fuller rear sound and deep under-seat warmth."
        }
        (Lang::Ru, K::SumWarm) => {
            "Богатый ночной круиз: полнее задние динамики и глубокий тёплый бас."
        }
        (Lang::En, K::SumStock) => {
            "Factory door speakers: front-focused midrange, like the stock radio."
        }
        (Lang::Ru, K::SumStock) => {
            "Заводские динамики двери: фронтальный звук, как у штатного радио."
        }
        (Lang::En, K::SumSpatial) => {
            "Maximum 360° width and reflections for full 3D immersion."
        }
        (Lang::Ru, K::SumSpatial) => {
            "Максимальная ширина 360° и отражения для полного 3D-погружения."
        }
        (Lang::En, K::LabelIntensity) => "Cabin effect",
        (Lang::Ru, K::LabelIntensity) => "Эффект кабины",
        (Lang::En, K::LabelRear) => "Rear speakers",
        (Lang::Ru, K::LabelRear) => "Задние динамики",
        (Lang::En, K::LabelPosition) => "Dashboard position",
        (Lang::Ru, K::LabelPosition) => "Положение панели",
        (Lang::En, K::PosLeft) => "Left of driver",
        (Lang::Ru, K::PosLeft) => "Левее водителя",
        (Lang::En, K::PosCenter) => "Centered",
        (Lang::Ru, K::PosCenter) => "По центру",
        (Lang::En, K::PosRight) => "Right of driver",
        (Lang::Ru, K::PosRight) => "Правее водителя",
        (Lang::En, K::BtnAttach) => "Attach to game",
        (Lang::Ru, K::BtnAttach) => "Подключить к игре",
        (Lang::En, K::BtnSteam) => "Launch via Steam",
        (Lang::Ru, K::BtnSteam) => "Запустить через Steam",
        (Lang::En, K::BtnPluginInstall) => "Install plugin",
        (Lang::Ru, K::BtnPluginInstall) => "Установить плагин",
        (Lang::En, K::BtnPluginRemove) => "Remove plugin",
        (Lang::Ru, K::BtnPluginRemove) => "Удалить плагин",
        (Lang::En, K::BtnOpenLog) => "Open log",
        (Lang::Ru, K::BtnOpenLog) => "Открыть лог",
        (Lang::En, K::LangSwitch) => "RU",
        (Lang::Ru, K::LangSwitch) => "EN",
        (Lang::En, K::Footer) => {
            "GPL-3.0 open source. Based on ets2-spatial-radio by uawannacry."
        }
        (Lang::Ru, K::Footer) => {
            "Опенсорс, GPL-3.0. Основано на ets2-spatial-radio (uawannacry)."
        }
    }
}

/// Dynamic status message kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S {
    GameNotFound,
    DllMissing,
    WaitingGame,
    Attached,
    InjectFailed,
    NotRunning,
    SteamNotFound,
    Timeout,
    PluginInstalled,
    PluginRemoved,
    PluginFailed,
    AlreadyLoaded,
}

/// Translate a status message.
pub fn s(lang: Lang, k: S) -> &'static str {
    match (lang, k) {
        (Lang::En, S::GameNotFound) => "Game not found. Install via Steam or pick the folder manually later.",
        (Lang::Ru, S::GameNotFound) => "Игра не найдена. Установите через Steam или укажите папку позже.",
        (Lang::En, S::DllMissing) => "CabinRadioDSP.dll not found next to the launcher.",
        (Lang::Ru, S::DllMissing) => "CabinRadioDSP.dll не найдена рядом с лаунчером.",
        (Lang::En, S::WaitingGame) => "Launching via Steam, waiting for the game to start...",
        (Lang::Ru, S::WaitingGame) => "Запускаю через Steam, жду старта игры...",
        (Lang::En, S::Attached) => "Attached: live 4.1 cabin DSP is active. Sliders work in real time.",
        (Lang::Ru, S::Attached) => "Подключено: 4.1 cabin DSP активен. Слайдеры работают в реальном времени.",
        (Lang::En, S::InjectFailed) => "Injection failed. Run the launcher as administrator and try again.",
        (Lang::Ru, S::InjectFailed) => "Ошибка внедрения. Запустите лаунчер от администратора и повторите.",
        (Lang::En, S::NotRunning) => "Game is not running.",
        (Lang::Ru, S::NotRunning) => "Игра не запущена.",
        (Lang::En, S::SteamNotFound) => "Steam not found in registry or default folders.",
        (Lang::Ru, S::SteamNotFound) => "Steam не найден в реестре или стандартных папках.",
        (Lang::En, S::Timeout) => "Game did not start within the timeout. Launch it manually from Steam.",
        (Lang::Ru, S::Timeout) => "Игра не запустилась за отведённое время. Запустите её вручную из Steam.",
        (Lang::En, S::PluginInstalled) => "Plugin installed: the DSP loads automatically with the game.",
        (Lang::Ru, S::PluginInstalled) => "Плагин установлен: DSP грузится автоматически вместе с игрой.",
        (Lang::En, S::PluginRemoved) => "Plugin removed.",
        (Lang::Ru, S::PluginRemoved) => "Плагин удалён.",
        (Lang::En, S::PluginFailed) => "Could not install/remove plugin (close the game first).",
        (Lang::Ru, S::PluginFailed) => "Не удалось установить/удалить плагин (сначала закройте игру).",
        (Lang::En, S::AlreadyLoaded) => "DSP is already loaded in the game.",
        (Lang::Ru, S::AlreadyLoaded) => "DSP уже загружен в игре.",
    }
}
