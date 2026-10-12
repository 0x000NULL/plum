//! zexdoc and zexall (Frank D. Cringle, GPL-2.0; agn453/ZEXALL at the commit in
//! scripts/fetch-tests.sh, `PLUM_TESTS_DIR/zex/*.com`) through the CP/M shim: every group must
//! print "OK" and none "ERROR".

use std::path::PathBuf;

fn com(name: &str) -> Option<PathBuf> {
    let p = plum_test::tests_dir()?.join("zex").join(name);
    if !p.is_file() {
        if plum_test::tests_required() {
            panic!("{} is missing (run scripts/fetch-tests.ps1)", p.display());
        }
        eprintln!("skip: {} missing", p.display());
        return None;
    }
    Some(p)
}

fn zex(name: &str) {
    let Some(p) = com(name) else {
        eprintln!("skip: PLUM_TESTS_DIR unset");
        return;
    };
    let bin = std::fs::read(&p).unwrap();
    let run = plum_test::cpm::run_com(&bin, 20_000_000_000, false).unwrap();
    eprintln!("{}\n({} instructions)", run.output, run.instructions);
    assert!(!run.output.contains("ERROR"), "{name} reported errors");
    assert!(run.output.contains("Tests complete"), "{name} did not complete");
    let oks = run.output.matches("OK").count();
    assert!(oks >= 67, "{name}: {oks} groups OK, want all 67");
}

#[test]
fn zexdoc() {
    zex("zexdoc.com");
}

#[test]
fn zexall() {
    zex("zexall.com");
}
