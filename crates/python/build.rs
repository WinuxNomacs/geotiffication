// macOS refuses a library with symbols it cannot find, and Python's are found only when Python loads the module.
// maturin passes this itself, but a plain `cargo build` of the workspace needs it too.
fn main() {
    pyo3_build_config::add_extension_module_link_args();
}
