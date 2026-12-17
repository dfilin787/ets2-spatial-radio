use cabin_dsp::{CabinSettings, Preset};
use cabin_inject::{inject_dll, install_plugin, launch_via_steam, locate_game_exe, plugin_installed, remove_plugin};
use cabin_shared::{BusWriter, CabinConfig};
use std::sync::Mutex;

struct AppState {
    bus: Option<BusWriter>,
    generation: u32,
}

#[tauri::command]
fn get_players() -> Vec<(u32, String)> {
    cabin_inject::find_players()
        .into_iter()
        .map(|(pid, label)| (pid, label.to_string()))
        .collect()
}

#[tauri::command]
fn inject_player(pid: u32) -> Result<(), String> {
    let dll = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("cabin_hook_game.dll");
    inject_dll(pid, dll.to_string_lossy().as_ref()).map_err(|e| e.to_string())
}

#[tauri::command]
fn attach_game(ets2: bool) -> Result<(), String> {
    let exe = if ets2 { "eurotrucks2.exe" } else { "amtrucks.exe" };
    let pid = cabin_inject::find_running_pid(exe).ok_or("game not running")?;
    let dll = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("cabin_hook_game.dll");
    inject_dll(pid, dll.to_string_lossy().as_ref()).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_game_path(ets2: bool) -> Option<String> {
    let exe = if ets2 { "eurotrucks2.exe" } else { "amtrucks.exe" };
    locate_game_exe(exe).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn launch_game(ets2: bool) -> Result<(), String> {
    let exe = if ets2 { "eurotrucks2.exe" } else { "amtrucks.exe" };
    launch_via_steam(exe).map_err(|e| e.to_string())
}

#[tauri::command]
fn update_settings(state: tauri::State<Mutex<AppState>>, preset: String, amount: f32, rear: f32, pos: f32) {
    let p = match preset.as_str() {
        "warm" => Preset::Warm,
        "stock" => Preset::Stock,
        "spatial" => Preset::Spatial,
        _ => Preset::Premium,
    };
    let s = CabinSettings::from_preset(p, amount, rear, pos);
    let mut st = state.lock().unwrap();
    st.generation = st.generation.wrapping_add(1);
    let cfg = CabinConfig {
        magic: cabin_shared::BUS_MAGIC,
        version: cabin_shared::BUS_VERSION,
        generation: st.generation,
        _pad: 0,
        settings: s,
        duck: 0.0,
        enabled: 1,
    };
    if let Some(bus) = st.bus.as_mut() {
        bus.write(&cfg);
    }
}

#[tauri::command]
fn toggle_plugin(ets2: bool) -> Result<bool, String> {
    let exe_name = if ets2 { "eurotrucks2.exe" } else { "amtrucks.exe" };
    let exe = locate_game_exe(exe_name).ok_or("Game not found")?;
    let dll = std::env::current_exe().unwrap().parent().unwrap().join("cabin_hook_game.dll");

    if plugin_installed(&exe) {
        remove_plugin(&exe).map_err(|e| e.to_string())?;
        Ok(false)
    } else {
        install_plugin(&exe, &dll).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Mutex::new(AppState {
            bus: BusWriter::create(),
            generation: 1,
        }))
        .invoke_handler(tauri::generate_handler![
            get_game_path,
            launch_game,
            update_settings,
            toggle_plugin,
            get_players,
            inject_player,
            attach_game
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
