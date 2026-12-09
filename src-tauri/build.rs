use std::path::PathBuf;
use std::process::Command;

fn main() {
    // Tauri embeds the desktop icon in the development binary.
    println!("cargo:rerun-if-changed=icons");
    build_dictation_helper();
    // Naming the commands makes each one need a grant in `capabilities/`. Only
    // Ruddy's own interface has those; the pages in the Page tab have none.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "load",
            "agents_status",
            "agent_options",
            "browser_status",
            "add_project",
            "remove_project",
            "get_thread",
            "send",
            "reply",
            "fork_draft",
            "fork",
            "answer_approval",
            "stop",
            "thread_do",
            "team_set",
            "team_assemble",
            "side_ask",
            "side_chats",
            "side_clear",
            "report",
            "rename_thread",
            "export_thread",
            "open_export",
            "pin_threads",
            "mark_unread",
            "archive_threads",
            "delete_threads",
            "copy_session_id",
            "open_in_terminal",
            "thread_menu",
            "review",
            "review_package",
            "review_lines",
            "review_image",
            "read_attachment",
            "message_attachments",
            "drafts_load",
            "always_apps",
            "forget_app",
            "draft_save",
            "draft_clear",
            "take_screenshot",
            "start_dictation",
            "stop_dictation",
            "cancel_dictation",
            "open_privacy_settings",
            "sidebar_shown",
            "title_bar_double_click",
            "agent_sign_in",
            "agent_sign_in_reply",
            "agent_sign_in_cancel",
            "agent_sign_out",
            "pane_open",
            "pane_bounds",
            "pane_show",
            "pane_reload",
            "pane_close",
            "media_find",
            "links_about",
            "link_app",
            "link_open",
            "link_reveal",
            "pi_providers",
            "pi_provider_sign_in",
            "pi_provider_reply",
            "pi_provider_cancel",
            "pi_provider_sign_out",
            "phone_status",
            "phone_set",
            "phone_keep_going",
            "phone_pair",
            "phone_paired",
            "phone_revoke",
            "phone_update_server",
        ]),
    ))
    .expect("failed to run tauri-build");
}

/// Builds `dictate/main.swift` into `ruddy-dictate`, next to Ruddy's own executable.
/// Without the Swift compiler (or off macOS) Ruddy still builds; dictation then says it is missing.
fn build_dictation_helper() {
    println!("cargo:rerun-if-changed=dictate/main.swift");
    println!("cargo:rerun-if-changed=dictate/Info.plist");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => return,
    };
    // OUT_DIR is target/<profile>/build/ruddy-<hash>/out; the executable sits in target/<profile>.
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let Some(profile_dir) = out_dir.ancestors().nth(3) else { return };
    let helper = profile_dir.join("ruddy-dictate");

    let built = Command::new("xcrun")
        .args(["swiftc", "-O", "-swift-version", "5", "-parse-as-library"])
        .args(["-target", &format!("{arch}-apple-macos13.0")])
        .arg("dictate/main.swift")
        .arg("-o")
        .arg(&helper)
        // The usage notes macOS shows when it asks for the microphone.
        .args(["-Xlinker", "-sectcreate", "-Xlinker", "__TEXT", "-Xlinker", "__info_plist"])
        .args(["-Xlinker", "dictate/Info.plist"])
        .status()
        .is_ok_and(|status| status.success());
    if built {
        println!("cargo:rustc-env=RUDDY_DICTATE_BUILT={}", helper.display());
    } else {
        println!(
            "cargo:warning=The dictation helper was not built. It needs the Swift compiler from Xcode \
             or its command line tools; Ruddy runs without dictation."
        );
    }
}
