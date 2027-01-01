

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    h3_app::diagnostics::install_panic_hook();
    h3_app::diagnostics::log_environment("main:start");

    if !h3_app::single_instance::ensure_primary() {
        h3_app::diagnostics::log("main:secondary_instance_exit");
        return;
    }
    h3_app::diagnostics::log("main:single_instance_ok");

    h3_app::bootstrap_win32();
    h3_app::diagnostics::log("main:bootstrap_ok");

    h3_app::run();
    h3_app::diagnostics::log("main:run_returned");
}
