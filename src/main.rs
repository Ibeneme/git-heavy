use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output, Stdio};
use std::thread;

const HELP: &str = "\
git-heavy: finds the files that make a repository big, including deleted ones.

USAGE:
    git heavy [OPTIONS] [REVISION]

ARGS:
    [REVISION]            Branch or range to check, such as main..HEAD [default: everything]

OPTIONS:
    -C, --repo <PATH>     Repository to check [default: current folder]
    -n, --limit <N>       How many files to show [default: 15]
    -m, --max <SIZE>      Exit with code 1 if one version of a file is bigger, such as 5MB,
                          or github for its 100 MB limit
    -s, --sort <KEY>      Order by stored, biggest or versions [default: stored]
    -b, --by <GROUP>      Add files up by type or top folder
    -x, --exclude <PATH>  Skip a file or folder, and can be repeated
    -d, --deleted         Only look at files that are not in HEAD
    -j, --json            Print JSON, with sizes in bytes
    -S, --staged          Check what is about to be committed instead of history
    -h, --help            Show this help
    -V, --version         Show the version

EXIT CODES:
    0  fine    1  a file is bigger than --max    2  something went wrong
";

#[derive(Debug, Default, Clone)]
struct File {
    path: String,
    versions: usize,
    /// Space used inside .git, after compression.
    stored: u64,
    /// Full size of the biggest version.
    biggest: u64,
    /// Not in HEAD any more.
    deleted: bool,
}

struct Options {
    repo: PathBuf,
    revision: Option<String>,
    limit: usize,
    max: Option<u64>,
    deleted: bool,
    exclude: Vec<String>,
    sort: fn(&File) -> u64,
    group: Option<fn(&str) -> String>,
    json: bool,
    staged: bool,
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("git-heavy: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let mut options = Options {
        repo: PathBuf::from("."),
        revision: None,
        limit: 15,
        max: None,
        deleted: false,
        exclude: Vec::new(),
        sort: |file| file.stored,
        group: None,
        json: false,
        staged: false,
    };
    let mut args = std::env::args_os().skip(1).map(|arg| arg.to_string_lossy().into_owned());
    while let Some(mut arg) = args.next() {
        // Allows --max=5MB as well as --max 5MB.
        let mut inline = None;
        if let Some((name, value)) = arg.split_once('=').filter(|(name, _)| name.starts_with("--")) {
            inline = Some(value.to_string());
            arg = name.to_string();
        }
        let mut value =
            || inline.take().or_else(|| args.next()).ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-C" | "--repo" => options.repo = PathBuf::from(value()?),
            "-n" | "--limit" => {
                options.limit = value()?.parse().map_err(|_| "--limit needs a whole number".to_string())?;
            }
            "-m" | "--max" => {
                let text = value()?;
                options.max =
                    Some(parse_size(&text).ok_or_else(|| format!("'{text}' is not a size like 5MB"))?);
            }
            "-x" | "--exclude" => options.exclude.push(value()?.trim_end_matches('/').to_string()),
            "-s" | "--sort" => {
                options.sort = match value()?.as_str() {
                    "stored" => |file| file.stored,
                    "biggest" => |file| file.biggest,
                    "versions" => |file| file.versions as u64,
                    other => {
                        return Err(format!("cannot sort by '{other}', use stored, biggest or versions"))
                    }
                }
            }
            "-b" | "--by" => {
                options.group = match value()?.as_str() {
                    "type" => Some(file_type),
                    "folder" => Some(top_folder),
                    other => return Err(format!("cannot group by '{other}', use type or folder")),
                }
            }
            "-j" | "--json" => options.json = true,
            "-d" | "--deleted" => options.deleted = true,
            "-S" | "--staged" => options.staged = true,
            "-h" | "--help" => return print(HELP).map(|()| true),
            "-V" | "--version" => {
                return print(concat!("git-heavy ", env!("CARGO_PKG_VERSION"), "\n")).map(|()| true)
            }
            other if other.starts_with('-') => return Err(format!("unknown option '{other}'")),
            _ if options.revision.is_none() => options.revision = Some(arg),
            _ => return Err("give only one revision".into()),
        }
        if inline.is_some() {
            return Err("that option does not take a value".into());
        }
    }

    if options.staged && options.revision.is_some() {
        return Err("--staged does not take a revision".into());
    }
    let (mut files, missing) = if options.staged { staged(&options.repo)? } else { history(&options)? };
    let current = current_files(&options.repo);
    for file in &mut files {
        file.deleted = !options.staged && !current.contains(&file.path);
    }
    files.retain(|file| {
        (file.deleted || !options.deleted) && !options.exclude.iter().any(|path| inside(&file.path, path))
    });
    let order =
        |a: &File, b: &File| (options.sort)(b).cmp(&(options.sort)(a)).then_with(|| a.path.cmp(&b.path));
    files.sort_by(order);
    let mut rows = options.group.map_or_else(|| files.clone(), |name| grouped(&files, name));
    rows.sort_by(order);
    let total: u64 = files.iter().map(|file| file.stored).sum();

    if options.json {
        let over: Vec<&File> =
            files.iter().filter(|file| options.max.is_some_and(|max| file.biggest > max)).collect();
        let items: Vec<String> = rows.iter().take(options.limit).map(json_file).collect();
        let too_big: Vec<String> = over.iter().map(|file| json_file(file)).collect();
        print(&format!(
            "{{\"stored\":{total},\"files\":{},\"shallow\":{},\"missing\":{missing},\"items\":[{}],\"over_max\":[{}]}}\n",
            files.len(),
            shallow(&options.repo),
            items.join(","),
            too_big.join(",")
        ))?;
        return Ok(over.is_empty());
    }

    let mut out = String::new();
    if files.is_empty() {
        out.push_str("No files found.\n");
    } else {
        let _ = writeln!(out, "{:>10}  {:>5}  {:>10}  {:>8}  FILE", "STORED", "SHARE", "BIGGEST", "VERSIONS");
        for file in rows.iter().take(options.limit) {
            let gone = if file.deleted { "  (deleted)" } else { "" };
            let share = file.stored as f64 * 100.0 / total.max(1) as f64;
            let _ = writeln!(
                out,
                "{:>10}  {share:>4.0}%  {:>10}  {:>8}  {}{gone}",
                size(file.stored),
                size(file.biggest),
                file.versions,
                clean(&file.path)
            );
        }
        let deleted: u64 = files.iter().filter(|file| file.deleted).map(|file| file.stored).sum();
        let _ = if options.staged {
            writeln!(
                out,
                "\n{} stored for {} about to be committed.",
                size(total),
                count(files.len(), "file")
            )
        } else {
            writeln!(
                out,
                "\n{} stored for {}. {} of it is for files that are not in HEAD.",
                size(total),
                count(files.len(), "file"),
                size(deleted)
            )
        };
    }
    if missing > 0 {
        let _ = writeln!(out, "Not counted, because this is a partial clone: {}.", count(missing, "object"));
    }

    if !options.staged && shallow(&options.repo) {
        out.push_str("This is a shallow clone, so older history was not counted.\n");
    }

    let mut passed = true;
    if let Some(max) = options.max {
        let over: Vec<&File> = files.iter().filter(|file| file.biggest > max).collect();
        passed = over.is_empty();
        if !passed {
            let _ = writeln!(out, "\nBigger than {}:", size(max));
            for file in over {
                let _ = writeln!(out, "  {}  {}", size(file.biggest), clean(&file.path));
            }
        }
    }
    print(&out)?;
    Ok(passed)
}

/// Lists every version of every file, then adds the sizes up by path.
fn history(options: &Options) -> Result<(Vec<File>, usize), String> {
    let mut list = git(&options.repo);
    list.args(["rev-list", "--objects"]);
    match &options.revision {
        // Stops a revision that starts with a dash from being read as an option.
        Some(revision) => list.args(["--end-of-options", revision, "--"]),
        None => list.arg("--all"),
    };
    // Piped straight into the next command, because a long history can list millions of objects.
    let mut list = list
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run git: {error}"))?;
    let objects = list.stdout.take().ok_or("could not read from git")?;
    let measured = measure(&options.repo, objects.into(), None);
    success(&list.wait_with_output().map_err(|error| error.to_string())?)?;
    measured
}

/// Lists the files that the next commit would add or change.
fn staged(repo: &Path) -> Result<(Vec<File>, usize), String> {
    let output = git(repo)
        .args(["diff", "--cached", "--raw", "-z", "--no-abbrev", "--no-renames", "--diff-filter=ACMT"])
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    success(&output)?;
    let mut objects = Vec::new();
    let mut parts = output.stdout.split(|byte| *byte == 0);
    while let (Some(info), Some(path)) = (parts.next(), parts.next()) {
        // Looks like ":100644 100644 <old id> <new id> M". Mode 160000 is a submodule, not a file.
        let info = String::from_utf8_lossy(info);
        let mut info = info.split(' ').skip(1);
        if let (Some(mode), Some(id)) = (info.next(), info.nth(1)) {
            if mode != "160000" {
                objects.extend(id.bytes().chain(*b" "));
                objects.extend(path.iter().map(|byte| if *byte == b'\n' { b' ' } else { *byte }));
                objects.push(b'\n');
            }
        }
    }
    measure(repo, Stdio::piped(), Some(objects))
}

fn success(output: &Output) -> Result<(), String> {
    if output.status.success() {
        return Ok(());
    }
    let reason = String::from_utf8_lossy(&output.stderr);
    Err(reason.lines().next().unwrap_or("git failed").trim_start_matches("fatal: ").to_string())
}

/// Reads "<id> <path>" lines and adds the sizes up by path.
fn measure(repo: &Path, source: Stdio, text: Option<Vec<u8>>) -> Result<(Vec<File>, usize), String> {
    let mut sizes = git(repo)
        .args(["cat-file", "--buffer"])
        .arg("--batch-check=%(objecttype) %(objectsize:disk) %(objectsize) %(rest)")
        .stdin(source)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run git: {error}"))?;
    // Written from another thread, because git answers while it is still reading.
    let writer =
        text.zip(sizes.stdin.take()).map(|(text, mut input)| thread::spawn(move || input.write_all(&text)));
    let output = sizes.stdout.take().ok_or("could not read from git")?;

    let mut files: HashMap<String, File> = HashMap::new();
    let mut missing = 0;
    for line in BufReader::new(output).split(b'\n') {
        let line = line.map_err(|error| format!("could not read from git: {error}"))?;
        let line = String::from_utf8_lossy(&line);
        if line.ends_with(" missing") && line.split(' ').count() == 2 {
            missing += 1;
            continue;
        }
        let mut parts = line.splitn(4, ' ');
        if parts.next() != Some("blob") {
            continue;
        }
        let mut number = || parts.next().and_then(|text| text.parse::<u64>().ok()).unwrap_or(0);
        let (stored, full) = (number(), number());
        let path = parts.next().unwrap_or("").to_string();
        let file = files.entry(path.clone()).or_insert_with(|| File { path, ..File::default() });
        file.versions += 1;
        file.stored += stored;
        file.biggest = file.biggest.max(full);
    }
    if let Some(writer) = writer {
        writer.join().map_err(|_| "could not talk to git")?.map_err(|error| error.to_string())?;
    }
    if !sizes.wait().map_err(|error| error.to_string())?.success() {
        return Err("git could not read some objects".into());
    }
    Ok((files.into_values().collect(), missing))
}

fn current_files(repo: &Path) -> HashSet<String> {
    let output = git(repo).args(["ls-tree", "-r", "-z", "--name-only", "--full-tree", "HEAD"]).output();
    output
        .map(|output| String::from_utf8_lossy(&output.stdout).split('\0').map(str::to_string).collect())
        .unwrap_or_default()
}

/// Adds files up under a shared name. A group counts as deleted when all of its files are.
fn grouped(files: &[File], name: fn(&str) -> String) -> Vec<File> {
    let mut groups: HashMap<String, File> = HashMap::new();
    for file in files {
        let path = name(&file.path);
        let group =
            groups.entry(path.clone()).or_insert_with(|| File { path, deleted: true, ..File::default() });
        group.versions += file.versions;
        group.stored += file.stored;
        group.biggest = group.biggest.max(file.biggest);
        group.deleted &= file.deleted;
    }
    groups.into_values().collect()
}

fn file_type(path: &str) -> String {
    match Path::new(path).extension() {
        Some(extension) => format!("*.{}", extension.to_string_lossy().to_lowercase()),
        None => "(no extension)".into(),
    }
}

fn top_folder(path: &str) -> String {
    path.split_once('/').map_or("(top level)".into(), |(folder, _)| format!("{folder}/"))
}

fn json_file(file: &File) -> String {
    let mut path = String::new();
    for c in file.path.chars() {
        match c {
            '"' | '\\' => path.extend(['\\', c]),
            c if c.is_control() => {
                let _ = write!(path, "\\u{:04x}", c as u32);
            }
            c => path.push(c),
        }
    }
    format!(
        "{{\"path\":\"{path}\",\"stored\":{},\"biggest\":{},\"versions\":{},\"deleted\":{}}}",
        file.stored, file.biggest, file.versions, file.deleted
    )
}

/// True for the path itself and for everything in it, but not for `docs2` when given `docs`.
fn inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// CI often fetches only the latest commit, which hides almost everything.
fn shallow(repo: &Path) -> bool {
    git(repo)
        .args(["rev-parse", "--is-shallow-repository"])
        .output()
        .is_ok_and(|output| output.stdout.starts_with(b"true"))
}

fn git(repo: &Path) -> Command {
    let mut command = Command::new("git");
    // Partial clones would otherwise download every missing file.
    command.env("GIT_NO_LAZY_FETCH", "1").arg("-C").arg(repo);
    command
}

/// File names can hold characters that would confuse a terminal.
fn clean(path: &str) -> String {
    path.chars().filter(|c| !c.is_control()).collect()
}

fn size(bytes: u64) -> String {
    let mut amount = bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        // Compared after rounding, so 1023.96 KB becomes 1.0 MB.
        if (amount * 10.0).round() / 10.0 < 1024.0 {
            return if unit == "B" { format!("{bytes} B") } else { format!("{amount:.1} {unit}") };
        }
        amount /= 1024.0;
    }
    format!("{amount:.1} TB")
}

fn count(number: usize, noun: &str) -> String {
    format!("{number} {noun}{}", if number == 1 { "" } else { "s" })
}

fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim().to_uppercase();
    if text == "GITHUB" {
        return Some(100 << 20);
    }
    let split = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let scale = match unit.trim() {
        "" | "B" => 1u64,
        "K" | "KB" => 1 << 10,
        "M" | "MB" => 1 << 20,
        "G" | "GB" => 1 << 30,
        "T" | "TB" => 1 << 40,
        _ => return None,
    };
    number.parse::<f64>().ok().map(|number| (number * scale as f64) as u64)
}

/// Like `print!`, but piping into `head` ends quietly instead of crashing.
fn print(text: &str) -> Result<(), String> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1536), "1.5 KB");
        assert_eq!(size(1024 * 1024 - 1), "1.0 MB");
    }

    #[test]
    fn sizes_are_parsed() {
        assert_eq!(parse_size("5MB"), Some(5 << 20));
        assert_eq!(parse_size("1.5 kb"), Some(1536));
        assert_eq!(parse_size("200"), Some(200));
        assert_eq!(parse_size("2TB"), Some(2 << 40));
        assert_eq!(parse_size("github"), Some(100 << 20));
        for bad in ["", "MB", "5XB", "1.2.3MB", "-5"] {
            assert_eq!(parse_size(bad), None, "{bad}");
        }
    }
}
