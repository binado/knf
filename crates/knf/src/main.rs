//! Standalone entry point for knf.

fn main() {
    // Terminal Ctrl-C reaches the child too. Stay alive to remove its snapshot.
    if let Err(err) = ctrlc::set_handler(|| {
        if !knf_cli::child_running() {
            std::process::exit(130);
        }
    }) {
        eprintln!("warning: Ctrl-C will not clean up the --exec snapshot: {err}");
    }
    std::process::exit(knf_cli::run_from(std::env::args_os()));
}
