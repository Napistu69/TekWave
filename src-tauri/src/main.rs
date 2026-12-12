// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--diagnose" || a == "--version" || a == "-V") {
        attach_console();
        if args.iter().any(|a| a == "--version" || a == "-V") {
            println!("TekWave {}", tekwave_core::VERSION);
            return;
        }
        let report = tekwave_lib::diagnose();
        let text = report.to_text();
        println!("{text}");
        let out = std::env::temp_dir().join("tekwave-diagnose.txt");
        if std::fs::write(&out, &text).is_ok() {
            println!("(also saved to {})", out.display());
        }
        std::process::exit(if report.ok { 0 } else { 1 });
    }
    tekwave_lib::run()
}

/// A GUI-subsystem exe has no console; borrow the parent's so --diagnose can print.
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_console() {}
