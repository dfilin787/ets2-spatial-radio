// Cabin Radio V2 — frontend logic

const { invoke } = (window as any).__TAURI__.core;
const i18n = {
  en: {
    game: "GAME",
    launch: "Launch via Steam",
    attach: "Attach",
    plugin: "Install plugin",
    sound: "SOUND",
    intensity: "Cabin effect",
    rear: "Rear speakers",
    position: "Dashboard position",
    players: "MUSIC PLAYERS",
    noPlayers: "No supported players running…",
    left: "left",
    center: "center",
    right: "right",
    attached: "attached · live DSP",
    injectFail: "injection failed",
    loading: "waiting…",
  },
  ru: {
    game: "ИГРА",
    launch: "Запустить через Steam",
    attach: "Подключить",
    plugin: "Установить плагин",
    sound: "ЗВУК",
    intensity: "Эффект кабины",
    rear: "Задние динамики",
    position: "Положение панели",
    players: "МУЗЫКАЛЬНЫЕ ПЛЕЕРЫ",
    noPlayers: "Нет запущенных плееров…",
    left: "левее",
    center: "по центру",
    right: "правее",
    attached: "подключено · DSP активен",
    injectFail: "ошибка внедрения",
    loading: "жду…",
  },
};

const i18nDict: Record<string, Record<string, string>> = {
  en: {}, ru: {}
};
let lang: "en" | "ru" = "en";
let gameEts2 = true;
let preset = "premium";
const playerToggles = new Map<number, boolean>();

const $ = (id: string) => document.getElementById(id)!;

const PRESETS = [
  { key: "premium", en: ["Premium", "Balanced 4.1 cabin"], ru: ["Премиум", "Сбалансированная кабина"] },
  { key: "warm", en: ["Warm", "Night cruise, deep bass"], ru: ["Тёплый", "Ночной круиз, бас глубже"] },
  { key: "stock", en: ["Stock Radio", "Factory door speakers"], ru: ["Штатное", "Заводские динамики"] },
  { key: "spatial", en: ["Spatial", "Max 360° immersion"], ru: ["Пространство", "Макс. 360° погружение"] },
];

function applyLang() {
  document.querySelectorAll("[data-i18n]").forEach((el) => {
    const key = (el as HTMLElement).dataset.i18n!;
    if ((i18n[lang] as any)[key]) el.textContent = (i18n[lang] as any)[key];
  });
  $("lang-btn").textContent = lang === "en" ? "RU" : "EN";
  renderPresets();
  renderPlayers();
}

function renderPresets() {
  const container = $("presets");
  container.innerHTML = "";
  for (const p of PRESETS) {
    const btn = document.createElement("button");
    btn.className = "preset" + (preset === p.key ? " active" : "");
    const [name, desc] = lang === "ru" ? p.ru : p.en;
    btn.innerHTML = `<span class="name">${name}</span><span class="desc">${desc}</span>`;
    btn.onclick = () => {
      preset = p.key;
      renderPresets();
      pushSettings();
    };
    container.appendChild(btn);
  }
}

async function pushSettings() {
  await invoke("update_settings", {
    preset,
    amount: parseInt(($("sl-intensity") as HTMLInputElement).value) / 100,
    rear: parseInt(($("sl-rear") as HTMLInputElement).value) / 100,
    pos: parseInt(($("sl-position") as HTMLInputElement).value) / 100,
  });
}

function showStatus(msg: string, kind: "ok" | "err" | "info") {
  const el = $("status");
  el.textContent = msg;
  el.className = `show ${kind}`;
  setTimeout(() => (el.className = ""), 5000);
}

async function refreshPath() {
  const p = await invoke("get_game_path", { ets2: gameEts2 });
  $("game-path").textContent = p || (lang === "ru" ? "не найдена" : "not found");
}

async function renderPlayers() {
  const players: [number, string][] = await invoke("get_players");
  const list = $("players-list");
  list.innerHTML = "";

  if (!players.length) {
    list.innerHTML = `<div class="empty-state">${(i18n[lang] as any).noPlayers}</div>`;
    return;
  }

  for (const [pid, name] of players) {
    const row = document.createElement("div");
    row.className = "player-row";
    const on = playerToggles.get(pid) || false;
    const icon = name.includes("foobar") ? "🎧" : name.includes("Spotify") ? "🎵" : "▶️";
    row.innerHTML = `
      <div class="player-icon">${icon}</div>
      <div class="player-info">
        <div class="player-name">${name}</div>
        <div class="player-status ${on ? "ok" : ""}" id="st-${pid}">${
          on ? (i18n[lang] as any).attached : "pid " + pid
        }</div>
      </div>
      <div class="toggle ${on ? "on" : ""}" data-pid="${pid}"></div>`;
    row.querySelector(".toggle")!.addEventListener("click", async (e) => {
      const t = e.currentTarget as HTMLElement;
      const pid = parseInt(t.dataset.pid!);
      const wasOn = playerToggles.get(pid) || false;
      if (wasOn) {
        playerToggles.set(pid, false);
        t.classList.remove("on");
        const st = $("st-" + pid);
        st.textContent = "pid " + pid;
        st.className = "player-status";
        return;
      }
      const status = $("st-" + pid);
      status.textContent = (i18n[lang] as any).loading;
      status.className = "player-status";
      try {
        await invoke("inject_player", { pid });
        playerToggles.set(pid, true);
        t.classList.add("on");
        status.textContent = (i18n[lang] as any).attached;
        status.className = "player-status ok";
      } catch (err) {
        status.textContent = (i18n[lang] as any).injectFail;
        status.className = "player-status err";
        showStatus(String(err), "err");
      }
    });
    list.appendChild(row);
  }
}

// ── Wire up ──
$("lang-btn").onclick = () => {
  lang = lang === "en" ? "ru" : "en";
  applyLang();
};

$("btn-ets2").onclick = () => {
  gameEts2 = true;
  $("btn-ets2").classList.add("active");
  $("btn-ats").classList.remove("active");
  refreshPath();
};

$("btn-ats").onclick = () => {
  gameEts2 = false;
  $("btn-ats").classList.add("active");
  $("btn-ets2").classList.remove("active");
  refreshPath();
};

$("btn-launch").onclick = async () => {
  showStatus(lang === "ru" ? "Запускаю через Steam…" : "Launching via Steam…", "info");
  try {
    await invoke("launch_game", { ets2: gameEts2 });
    // Poll for attach
    const poll = setInterval(async () => {
      try {
        const players = await invoke("get_players");
        void players;
        await invoke("attach_game", { ets2: gameEts2 });
        clearInterval(poll);
        showStatus(
          lang === "ru" ? "Подключено: DSP активен" : "Attached: DSP active",
          "ok"
        );
      } catch {
        // keep polling
      }
    }, 2000);
    setTimeout(() => clearInterval(poll), 90000);
  } catch (err) {
    showStatus(String(err), "err");
  }
};

$("btn-attach").onclick = async () => {
  try {
    await invoke("attach_game", { ets2: gameEts2 });
    showStatus(lang === "ru" ? "Подключено" : "Attached", "ok");
  } catch (err) {
    showStatus(String(err), "err");
  }
};

$("btn-plugin").onclick = async () => {
  try {
    const installed: boolean = await invoke("toggle_plugin", { ets2: gameEts2 });
    const label = installed
      ? lang === "ru" ? "Плагин установлен" : "Plugin installed"
      : lang === "ru" ? "Плагин удалён" : "Plugin removed";
    $("btn-plugin").textContent = installed
      ? lang === "ru" ? "Удалить плагин" : "Remove plugin"
      : lang === "ru" ? "Установить плагин" : "Install plugin";
    showStatus(label, "ok");
  } catch (err) {
    showStatus(String(err), "err");
  }
};

$("btn-refresh").onclick = () => renderPlayers();

$("sl-intensity").oninput = (e) => {
  $("val-intensity").textContent = (e.target as HTMLInputElement).value + "%";
  pushSettings();
};
$("sl-rear").oninput = (e) => {
  $("val-rear").textContent = (e.target as HTMLInputElement).value + "%";
  pushSettings();
};
$("sl-position").oninput = (e) => {
  const v = parseInt((e.target as HTMLInputElement).value);
  const label = v < -15 ? (i18n[lang] as any).left : v > 15 ? (i18n[lang] as any).right : (i18n[lang] as any).center;
  $("val-position").textContent = label;
  pushSettings();
};

// Init
applyLang();
refreshPath();
renderPlayers();
pushSettings();
setInterval(renderPlayers, 5000);
