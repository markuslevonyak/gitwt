//! Behavior of the gitwt binary against a real Git installation.

mod clone;
mod common;
mod init;

use common::{Temp, gitwt, main_config, text};

#[test]
fn help_and_usage_exit_codes() {
    let temp = Temp::new();
    let config = main_config(&temp);
    let help = gitwt(temp.path(), &config, &["--help"]);
    assert_eq!(help.status.code(), Some(0));
    let help_text = text(&help.stdout);
    assert!(help_text.contains("init"), "{help_text}");
    assert!(help_text.contains("clone"), "{help_text}");

    let version = gitwt(temp.path(), &config, &["--version"]);
    assert_eq!(version.status.code(), Some(0));
    assert_eq!(
        text(&version.stdout).trim(),
        format!("gitwt {}", env!("CARGO_PKG_VERSION"))
    );

    let none = gitwt(temp.path(), &config, &[]);
    assert_eq!(none.status.code(), Some(129));
}
