//! The trusted launcher KubeCortex starts a sidecar through on Linux and macOS.
//! The work is in `kubecortex_plugin_host::sidecar::sandbox::launch`.

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    kubecortex_plugin_host::sidecar::sandbox::launch::main()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!("kubecortex-sandbox-launch is for Linux and macOS");
    std::process::exit(125);
}
