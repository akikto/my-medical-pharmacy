// Prevents an extra console window from opening behind the app in Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    medicine_inventory_pos_lib::run();
}
