use std::path::PathBuf;
use std::process::Command;

fn main() {
    // Tauri embeds the desktop icon in the development binary.
    println!("cargo:rerun-if-changed=icons");
    build_dictation_helper();
    // Naming the commands makes each one need a grant in `capabilities/`. Only
    // Ruddy's own interface has those; the pages in the Page tab have none.
    tauri_build::try_build(windows_manifest(tauri_build::Attributes::new()).app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "load",
            "kept_load",
            "kept_save",
            "agents_status",
            "agent_command_set",
            "agent_command_test",
            "agent_options",
            "agy_usage",
            "usage_cached",
            "usage_refresh",
            "browser_status",
            "browser_switches",
            "browser_switch",
            "open_browsers",
            "close_browser",
            "close_browsers_after",
            "open_pages",
            "add_project",
            "recent_folders",
            "remove_project",
            "get_thread",
            "send",
            "reply",
            "fork_draft",
            "fork",
            "answer_approval",
            "answer_questions",
            "stop",
            "thread_do",
            "step_output",
            "step_detail",
            "team_set",
            "team_carried",
            "team_apply",
            "team_assemble",
            "team_draft_prompts",
            "side_ask",
            "side_chats",
            "side_clear",
            "report",
            "set_agy_auto_compact",
            "set_grok_auto_compact",
            "set_codex_auto_compact",
            "set_pi_auto_compact",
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
            "storage_stats",
            "storage_set_policy",
            "storage_clean_logs",
            "storage_clean",
            "thread_session_expired",
            "thread_reset_session",
            "review",
            "watch_project",
            "review_package",
            "review_lines",
            "review_image",
            "git_commit",
            "git_push",
            "git_create_pr",
            "git_pr",
            "git_undo_commit",
            "read_attachment",
            "keep_file",
            "message_attachments",
            "drafts_load",
            "always_apps",
            "forget_app",
            "codex_computer_use_status",
            "draft_save",
            "draft_clear",
            "take_screenshot",
            "start_dictation",
            "stop_dictation",
            "cancel_dictation",
            "voice_typing",
            "voice_view",
            "voice_active",
            "voice_use",
            "voice_model",
            "voice_save_key",
            "voice_save_custom",
            "voice_remove",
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
            "reply_answers",
            "links_about",
            "link_app",
            "link_open",
            "link_reveal",
            "preview_file",
            "preview_path",
            "text_editor",
            "text_open",
            "text_read",
            "text_write",
            "pi_providers",
            "pi_provider_sign_in",
            "pi_provider_reply",
            "pi_provider_cancel",
            "pi_provider_sign_out",
            "phone_status",
            "phone_set",
            "phone_keep_going",
            "phone_agy_keep_going",
            "phone_agy_pair",
            "phone_agy_sync",
            "phone_grok_answer",
            "phone_grok_unpair",
            "phone_grok_take_over",
            "phone_grok_sync",
            "phone_pair",
            "phone_paired",
            "phone_revoke",
            "phone_update_server",
            "prepare_app_update",
            "restart_to_update",
            "cli_updates",
            "cli_update",
            "cli_update_cancel",
            "cli_update_open_app",
        ]),
    ))
    .expect("failed to run tauri-build");
}

/// On Windows, Tauri's manifest (Common Controls 6) goes in through the linker rather than as a
/// resource of the app alone, so the test programs get it too: without it they cannot start
/// (STATUS_ENTRYPOINT_NOT_FOUND).
fn windows_manifest(attributes: tauri_build::Attributes) -> tauri_build::Attributes {
    println!("cargo:rerun-if-changed=windows-app-manifest.xml");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return attributes;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    attributes.windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest())
}

/// Builds `dictate/main.swift` into `ruddy-dictate`, next to Ruddy's own executable, and copies
/// it to `binaries/ruddy-dictate-<target>`, where `tauri.macos.conf.json` has the bundler put it
/// inside the app and sign it. Without the Swift compiler Ruddy still builds; the copy is then a
/// stand-in that says dictation is missing.
fn build_dictation_helper() {
    println!("cargo:rerun-if-changed=dictate/main.swift");
    println!("cargo:rerun-if-changed=dictate/Bilingual.swift");
    println!("cargo:rerun-if-changed=dictate/Info.plist");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let target = std::env::var("TARGET").expect("cargo sets TARGET");
    let bundled = PathBuf::from("binaries").join(format!("ruddy-dictate-{target}"));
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
        .args(["dictate/main.swift", "dictate/Bilingual.swift"])
        .arg("-o")
        .arg(&helper)
        // The usage notes macOS shows when it asks for the microphone.
        .args(["-Xlinker", "-sectcreate", "-Xlinker", "__TEXT", "-Xlinker", "__info_plist"])
        .args(["-Xlinker", "dictate/Info.plist"])
        .status()
        .is_ok_and(|status| status.success());
    println!("cargo:rerun-if-env-changed=RUDDY_REQUIRE_DICTATION");
    // A release build must not ship the stand-in in its place.
    if !built && std::env::var("RUDDY_REQUIRE_DICTATION").as_deref() == Ok("1") {
        panic!("RUDDY_REQUIRE_DICTATION is set and the dictation helper did not build (swiftc, macOS 26 SDK).");
    }
    let bytes = if built {
        println!("cargo:rustc-env=RUDDY_DICTATE_BUILT={}", helper.display());
        std::fs::read(&helper).expect("read the dictation helper")
    } else {
        println!(
            "cargo:warning=The dictation helper was not built. It needs the Swift compiler from Xcode \
             or its command line tools; Ruddy runs without dictation."
        );
        STAND_IN.as_bytes().to_vec()
    };
    put_for_bundle(&bundled, &bytes);
}

/// Answers as the helper does when it cannot run, so the window says why.
const STAND_IN: &str = "#!/bin/sh\n\
echo '{\"type\":\"error\",\"code\":\"missing\",\"message\":\"Dictation is not part of this build of Ruddy.\"}'\n\
exit 1\n";

/// Writes the helper where the bundler takes it from. An unchanged copy is left alone, so its
/// time does not change and Cargo does not run this script again on every build.
fn put_for_bundle(path: &std::path::Path, bytes: &[u8]) {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return;
    }
    std::fs::create_dir_all(path.parent().expect("binaries/")).expect("make binaries/");
    std::fs::write(path, bytes).expect("copy the dictation helper into binaries/");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("make the helper executable");
    }
}
