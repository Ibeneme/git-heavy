use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

struct Repo(PathBuf);

impl Repo {
    fn new() -> Repo {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("git-heavy-{}-{number}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let repo = Repo(root);
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }

    fn commit(&self, name: &str, bytes: &[u8]) {
        fs::write(self.0.join(name), bytes).unwrap();
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "-m", "Save a file"]);
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let output =
            Command::new(env!("CARGO_BIN_EXE_git-heavy")).current_dir(&self.0).args(args).output().unwrap();
        (output.status.code().unwrap(), String::from_utf8(output.stdout).unwrap())
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Bytes that do not compress, so sizes are predictable.
fn noise(length: usize, mut seed: u32) -> Vec<u8> {
    (0..length)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as u8
        })
        .collect()
}

#[test]
fn deleted_files_are_still_counted() {
    let repo = Repo::new();
    repo.commit("my video.mp4", &noise(200_000, 7));
    repo.commit("small.txt", b"hello");
    repo.commit("small.txt", b"hello again");
    fs::remove_file(repo.0.join("my video.mp4")).unwrap();
    repo.commit("other.txt", b"x");
    let (code, text) = repo.run(&[]);
    assert_eq!(code, 0);
    let first = text.lines().nth(1).unwrap();
    assert!(first.contains("195.") && first.ends_with("my video.mp4  (deleted)"), "{text}");
    let small = text.lines().find(|line| line.ends_with("small.txt")).unwrap();
    assert!(small.contains("  2  "), "{text}");
}

#[test]
fn max_fails_only_for_files_in_range() {
    let repo = Repo::new();
    repo.commit("big.bin", &noise(20_000, 3));
    repo.git(&["switch", "--quiet", "--create", "feature"]);
    repo.commit("tiny.txt", b"hi");
    assert_eq!(repo.run(&["--max", "10KB"]).0, 1);
    assert_eq!(repo.run(&["--max", "20KB"]).0, 0);
    assert_eq!(repo.run(&["--max", "10KB", "main..feature"]).0, 0);
}

#[test]
fn bad_input_is_an_error() {
    let repo = Repo::new();
    assert_eq!(repo.run(&[]), (0, "No files found.\n".into()));
    assert_eq!(repo.run(&["no-such-branch"]).0, 2);
    assert_eq!(repo.run(&["--max", "huge"]).0, 2);
    assert_eq!(repo.run(&["--repo", "/no/such/folder"]).0, 2);
}

#[test]
fn one_file_is_not_called_files() {
    let repo = Repo::new();
    repo.commit("a.txt", b"a");
    assert!(repo.run(&[]).1.contains(" stored for 1 file. "));
    repo.commit("b.txt", b"b");
    assert!(repo.run(&[]).1.contains(" stored for 2 files. "));
}

#[test]
fn shallow_clones_are_pointed_out() {
    let repo = Repo::new();
    repo.commit("a.txt", b"a");
    repo.commit("b.txt", b"b");
    assert!(!repo.run(&[]).1.contains("shallow"));
    let source = format!("file://{}", repo.0.display());
    repo.git(&["clone", "--quiet", "--depth", "1", &source, "copy"]);
    assert!(repo.run(&["--repo", "copy"]).1.contains("This is a shallow clone"));
}

#[test]
fn values_can_follow_an_equals_sign() {
    let repo = Repo::new();
    repo.commit("big.bin", &noise(20_000, 3));
    assert_eq!(repo.run(&["--max=10KB"]).0, 1);
    assert_eq!(repo.run(&["--max=20KB", "--limit=1"]).0, 0);
    assert_eq!(repo.run(&["--max="]).0, 2);
}

#[test]
fn deleted_hides_files_that_still_exist() {
    let repo = Repo::new();
    repo.commit("gone.txt", b"gone");
    repo.commit("kept.txt", b"kept");
    fs::remove_file(repo.0.join("gone.txt")).unwrap();
    repo.commit("kept.txt", b"kept still");
    let (_, text) = repo.run(&["--deleted"]);
    assert!(text.contains("gone.txt") && !text.contains("kept.txt"), "{text}");
}

#[test]
fn excluded_paths_are_skipped() {
    let repo = Repo::new();
    fs::create_dir(repo.0.join("docs")).unwrap();
    repo.commit("docs/big.bin", &noise(20_000, 3));
    repo.commit("docs2.txt", b"hi");
    assert_eq!(repo.run(&["--max", "10KB"]).0, 1);
    let (code, text) = repo.run(&["--max", "10KB", "--exclude", "docs/"]);
    assert_eq!(code, 0);
    assert!(text.contains("docs2.txt") && !text.contains("big.bin"), "{text}");
}

#[test]
fn the_biggest_version_is_shown() {
    let repo = Repo::new();
    repo.commit("log.txt", &[b'a'; 4096]);
    repo.commit("log.txt", b"short");
    let (_, text) = repo.run(&[]);
    assert!(text.lines().nth(1).unwrap().contains("  4.0 KB  "), "{text}");
}

#[test]
fn files_can_be_sorted() {
    let repo = Repo::new();
    repo.commit("big.bin", &noise(20_000, 3));
    repo.commit("busy.txt", b"1");
    repo.commit("busy.txt", b"2");
    let first = |args: &[&str]| repo.run(args).1.lines().nth(1).unwrap().to_string();
    assert!(first(&["--sort", "versions"]).ends_with("busy.txt"));
    assert!(first(&["--sort", "biggest"]).ends_with("big.bin"));
    assert_eq!(repo.run(&["--sort", "colour"]).0, 2);
}

#[test]
fn files_can_be_grouped_by_type() {
    let repo = Repo::new();
    repo.commit("a.PNG", &noise(20_000, 3));
    repo.commit("b.png", &noise(20_000, 5));
    repo.commit("Makefile", b"all:");
    let (code, text) = repo.run(&["--by", "type", "--max", "10KB"]);
    let first = text.lines().nth(1).unwrap();
    assert!(first.contains("  2  ") && first.ends_with("*.png"), "{text}");
    assert!(text.contains("(no extension)"), "{text}");
    assert!(code == 1 && text.contains("a.PNG"), "--max still names files: {text}");
}

#[test]
fn files_can_be_grouped_by_folder() {
    let repo = Repo::new();
    fs::create_dir_all(repo.0.join("site/img")).unwrap();
    repo.commit("site/img/a.bin", &noise(9_000, 3));
    repo.commit("site/b.bin", &noise(9_000, 5));
    repo.commit("readme.txt", b"hi");
    let (_, text) = repo.run(&["--by", "folder"]);
    let first = text.lines().nth(1).unwrap();
    assert!(first.contains("  2  ") && first.ends_with("site/"), "{text}");
    assert!(text.contains("(top level)"), "{text}");
    assert_eq!(repo.run(&["--by", "colour"]).0, 2);
}

#[test]
fn json_is_escaped_and_keeps_the_exit_code() {
    let repo = Repo::new();
    assert!(repo.run(&["--json"]).1.contains("\"items\":[],\"over_max\":[]"));
    repo.commit("a \"b\".bin", &noise(20_000, 3));
    let (code, text) = repo.run(&["--json", "--max", "10KB"]);
    let file = "\"path\":\"a \\\"b\\\".bin\"";
    assert_eq!((code, text.matches(file).count()), (1, 2), "{text}");
    assert!(text.contains("\"biggest\":20000,\"versions\":1,\"deleted\":false"), "{text}");
}

#[test]
fn staged_files_are_checked_before_the_commit() {
    let repo = Repo::new();
    fs::write(repo.0.join("first.bin"), noise(20_000, 3)).unwrap();
    repo.git(&["add", "--all"]);
    assert_eq!(repo.run(&["--staged", "--max", "10KB"]).0, 1, "works before the first commit");
    repo.commit("first.bin", &noise(20_000, 3));
    assert_eq!(repo.run(&["--staged", "--max", "10KB"]), (0, "No files found.\n".into()));
    fs::write(repo.0.join("my file.txt"), b"hi").unwrap();
    repo.git(&["add", "--all"]);
    fs::write(repo.0.join("unstaged.txt"), b"hi").unwrap();
    let (code, text) = repo.run(&["--staged", "--max", "10KB"]);
    assert!(code == 0 && text.contains("my file.txt") && !text.contains("(deleted)"), "{text}");
    assert!(!text.contains("unstaged.txt"), "{text}");
    assert_eq!(repo.run(&["--staged", "main"]).0, 2);
}
