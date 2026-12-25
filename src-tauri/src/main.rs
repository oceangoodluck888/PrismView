#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Some(code) = imagetools_lib::thumbnail_cli::try_run_cli_thumbnailer() {
        std::process::exit(code);
    }
    imagetools_lib::run();
}
