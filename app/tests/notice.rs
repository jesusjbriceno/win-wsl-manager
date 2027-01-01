//! The end-of-run notification's plain words (V9b, V9c, X11): exhaustive over the notice
//! kind, the end and the language, with no wildcard that could call itself; the backup's
//! words stay exactly as they were and the install has its own, carrying no distro names,
//! paths or WSL messages.

use win_wsl_manager::backup_ui::RunEnd;
use win_wsl_manager::{balloon_text, creation_balloon_text, CreationEnding, Notice};

#[test]
fn every_notice_has_its_own_plain_words_in_both_languages() {
    for lang in ["es", "en"] {
        for end in [RunEnd::Done, RunEnd::Cancelled, RunEnd::Failed] {
            let (title, body) = balloon_text(Notice::Backup, end, lang);
            assert!(!title.is_empty() && !body.is_empty(), "backup {end:?} {lang}");
            assert!(title.contains("Copia") || title.contains("Backup"), "{title}");
            let (title, body) = balloon_text(Notice::Install, end, lang);
            assert!(!title.is_empty() && !body.is_empty(), "install {end:?} {lang}");
            assert!(title.contains("Instalaci") || title.contains("Install"), "{title}");
            for text in [title, body] {
                for bad in ["\\", "/", "C:", "wsl.exe", "Alpha", "Ubuntu"] {
                    assert!(!text.contains(bad), "the notice carries {bad}: {text}");
                }
            }
        }
    }
}

#[test]
fn the_backup_words_are_exactly_as_before() {
    assert_eq!(balloon_text(Notice::Backup, RunEnd::Done, "es"), ("Copia de seguridad", "La copia de seguridad terminó bien."));
    assert_eq!(balloon_text(Notice::Backup, RunEnd::Cancelled, "es"), ("Copia de seguridad", "La copia de seguridad se canceló."));
    assert_eq!(balloon_text(Notice::Backup, RunEnd::Failed, "es"), ("Copia de seguridad", "La copia de seguridad no terminó."));
    assert_eq!(balloon_text(Notice::Backup, RunEnd::Done, "en"), ("Backup", "The backup finished well."));
    assert_eq!(balloon_text(Notice::Backup, RunEnd::Cancelled, "en"), ("Backup", "The backup was cancelled."));
    assert_eq!(balloon_text(Notice::Backup, RunEnd::Failed, "en"), ("Backup", "The backup did not finish."));
}

#[test]
fn the_install_words_do_not_speak_of_backups_and_cancelling_ends_as_failed() {
    for lang in ["es", "en"] {
        let done = balloon_text(Notice::Install, RunEnd::Done, lang);
        assert!(!done.1.to_lowercase().contains("copia") && !done.1.to_lowercase().contains("backup"), "{done:?}");
        // An install run is never cancelled from the application (J10): it reads as failed.
        assert_eq!(balloon_text(Notice::Install, RunEnd::Cancelled, lang), balloon_text(Notice::Install, RunEnd::Failed, lang));
    }
}

#[test]
fn the_five_creation_endings_have_their_exact_plain_words_in_both_languages() {
    assert_eq!(
        creation_balloon_text(CreationEnding::Created, "es"),
        ("Creación", "El entorno nuevo está listo.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::PlatformReady, "es"),
        ("Creación", "WSL2 está listo. Falta crear el entorno: vuelve a la aplicación.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::RestartNeeded, "es"),
        ("Creación", "Falta reiniciar Windows para seguir.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::Cancelled, "es"),
        ("Creación", "La creación se canceló.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::NotFinished, "es"),
        ("Creación", "La creación no terminó. Abre la aplicación para ver qué pasó.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::Created, "en"),
        ("Creation", "The new environment is ready.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::PlatformReady, "en"),
        ("Creation", "WSL2 is ready. The environment still has to be created: go back to the application.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::RestartNeeded, "en"),
        ("Creation", "Windows needs to restart to continue.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::Cancelled, "en"),
        ("Creation", "The creation was cancelled.")
    );
    assert_eq!(
        creation_balloon_text(CreationEnding::NotFinished, "en"),
        ("Creation", "The creation did not finish. Open the application to see what happened.")
    );
}

#[test]
fn the_creation_notice_carries_no_names_paths_codes_and_the_install_stays_as_before() {
    for lang in ["es", "en"] {
        for ending in [
            CreationEnding::Created,
            CreationEnding::PlatformReady,
            CreationEnding::RestartNeeded,
            CreationEnding::Cancelled,
            CreationEnding::NotFinished,
        ] {
            let (title, body) = creation_balloon_text(ending, lang);
            assert!(!title.is_empty() && !body.is_empty(), "creation {ending:?} {lang}");
            assert!(title.contains("Creaci") || title.contains("Creation"), "{title}");
            for text in [title, body] {
                for bad in [
                    "\\", "/", "C:", "wsl.exe", "Ubuntu", "wwm-lab", "pending-restart", "elevation-ambiguous",
                    "platform-not-enabled", "virtualization-off", "platform-unproven",
                    "distro-install-failed", "distro-missing",
                ] {
                    assert!(!text.contains(bad), "the creation notice carries {bad}: {text}");
                }
            }
        }
    }
    assert_eq!(balloon_text(Notice::Install, RunEnd::Done, "es"), ("Instalación", "La instalación terminó bien."));
    assert_eq!(balloon_text(Notice::Install, RunEnd::Cancelled, "es"), ("Instalación", "La instalación no terminó."));
    assert_eq!(balloon_text(Notice::Install, RunEnd::Failed, "es"), ("Instalación", "La instalación no terminó."));
    assert_eq!(balloon_text(Notice::Install, RunEnd::Done, "en"), ("Install", "The installation finished well."));
    assert_eq!(balloon_text(Notice::Install, RunEnd::Cancelled, "en"), ("Install", "The installation did not finish."));
    assert_eq!(balloon_text(Notice::Install, RunEnd::Failed, "en"), ("Install", "The installation did not finish."));
}
