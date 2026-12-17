//! Minimal CLI to exercise the injection path during M1 (before the GUI launcher
//! exists). Usage:
//!   cabin-cli locate [eurotrucks2.exe|amtrucks.exe]
//!   cabin-cli inject <exe-name> <dll-path>
//!   cabin-cli launch <exe-name> <dll-path> [--no-inject]

use cabin_inject::{find_running_pid, inject_dll, locate_game_exe};
use std::process::Command;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: cabin-cli <locate|inject|launch> ...");
        std::process::exit(2);
    }
    match args[1].as_str() {
        "locate" => {
            let exe = args.get(2).map(String::as_str).unwrap_or("eurotrucks2.exe");
            match locate_game_exe(exe) {
                Some(p) => println!("{}", p.display()),
                None => {
                    eprintln!("not found: {exe}");
                    std::process::exit(1);
                }
            }
        }
        "inject" => {
            let exe = args.get(2).expect("exe-name");
            let dll = args.get(3).expect("dll-path");
            match find_running_pid(exe) {
                Some(pid) => {
                    println!("found {exe} pid={pid}; injecting {dll}");
                    match inject_dll(pid, dll) {
                        Ok(()) => println!("injected OK"),
                        Err(e) => {
                            eprintln!("inject failed: {e}");
                            std::process::exit(1);
                        }
                    }
                }
                None => {
                    eprintln!("{exe} not running");
                    std::process::exit(1);
                }
            }
        }
        "steam" => {
            match cabin_inject::find_steam_exe() {
                Some(p) => println!("steam exe: {}", p.display()),
                None => println!("steam NOT found"),
            }
        }
        "launch" => {
            let exe = args.get(2).expect("exe-name");
            let dll = args.get(3).expect("dll-path");
            let game = locate_game_exe(exe).unwrap_or_else(|| {
                eprintln!("game not found: {exe}");
                std::process::exit(1);
            });
            println!("launching {}", game.display());
            let mut cmd = Command::new(&game);
            cmd.current_dir(game.parent().unwrap());
            let child = cmd.spawn().expect("spawn game");
            println!("spawned pid={}", child.id());
            // Give the process a moment to initialise before injecting.
            std::thread::sleep(std::time::Duration::from_secs(3));
            match inject_dll(child.id(), dll) {
                Ok(()) => println!("injected OK into pid {}", child.id()),
                Err(e) => eprintln!("inject failed: {e}"),
            }
        }
        other => {
            eprintln!("unknown command: {other}");
            std::process::exit(2);
        }
    }
}
