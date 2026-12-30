//! The end-of-run notification's plain words (V9b, V9c, X11): exhaustive over the notice
//! kind, the end and the language, with no wildcard that could call itself; the backup's
//! words stay exactly as they were and the install has its own, carrying no distro names,
//! paths or WSL messages.

use win_wsl_manager::backup_ui::RunEnd;
use win_wsl_manager::{balloon_text, Notice};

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
