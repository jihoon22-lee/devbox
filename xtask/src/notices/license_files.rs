//! The license files of one package: which files count, and their text normalized for comparison.

use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};

/// A file is a license file when its lower-cased name starts with one of these: `LICENSE`, `LICENSE-MIT`,
/// `LICENCE.txt`, `COPYING.LESSER`, `NOTICE`, or `OFL.txt` (the SIL Open Font License that fonts ship).
const LICENSE_FILE_PREFIXES: [&str; 5] = ["license", "licence", "copying", "notice", "ofl"];
/// A folder of other people's packages: its license files are not this package's.
const DEPENDENCY_FOLDER: &str = "node_modules";
/// Extensions of files that are not license text although their names start like a license file.
///
/// The scan covers the whole package folder, where such files exist: source (`src/license.rs`), generated
/// JavaScript (`lib/misc/licenses.js` in `@iconify/utils`), scripts (`license-update.mjs` in cytoscape),
/// SPDX documents (the `LICENSE.spdx` of the Tauri crates), markup and data (`license.html`,
/// `licenses.json`) and binaries. What is left is plain text: no extension, `.txt`, `.md`, `.rst`, or a
/// suffix that names a license or a project (`LICENSE-APACHE-2.0`, `LICENSE.httprouter`, `COPYING.LIB`).
///
/// An unlisted suffix is read: losing a license text is worse than including an odd file. So the list
/// holds only suffixes that name a file type far more often than anything else. It leaves out suffixes
/// that more likely mark a translated license, as language codes do (`.pl`, `.cs`), and suffixes that
/// name a plausible project (`.lib`, `.node`, `.cc`). A suffix that is also a language code stays when
/// the file type is far more common under that name: `.ts` (Tsonga, but TypeScript) and `.so` (Somali,
/// but shared libraries). All lower case.
const NOT_TEXT_EXTENSIONS: &[&str] = &[
    // source code
    "rs", "c", "cpp", "cxx", "h", "hh", "hpp", "hxx", "go", "java", "kt", "kts", "scala", "swift",
    "rb", "py", "pyi", "pyc", "php", "lua", "dart", "ex", "exs", "erl", "hs", "zig",
    // JavaScript and TypeScript, source and generated (`.d.ts`, `.min.js`, `.js.map`)
    "js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "vue", "svelte", "map",
    // shell and Windows scripts
    "sh", "bash", "zsh", "fish", "bat", "cmd", "ps1",
    // markup, styles, data and configuration; `spdx` is the SPDX document format
    "html", "htm", "xhtml", "xml", "svg", "css", "scss", "sass", "less", "json", "json5", "jsonc",
    "yaml", "yml", "toml", "ini", "cfg", "csv", "tsv", "sql", "proto", "plist", "spdx",
    // images, fonts, documents and archives
    "png", "jpg", "jpeg", "gif", "bmp", "ico", "webp", "avif", "woff", "woff2", "ttf", "otf", "eot",
    "pdf", "doc", "docx", "odt", "zip", "gz", "tgz", "tar", "xz", "bz2", "zst", "7z",
    // compiled code and native libraries
    "wasm", "so", "dll", "dylib", "exe", "obj", "rlib", "jar",
];

/// Normalized text of one license file that is named, not searched for (a bundled font's). It must
/// exist and must not be blank: a notice without its license text is the failure to catch.
pub fn read_license_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path)
        .with_context(|| format!("라이선스 파일을 읽지 못했습니다: {}", path.display()))?;
    let text = normalize_text(&String::from_utf8_lossy(&bytes));
    if text.is_empty() {
        bail!("라이선스 파일이 비어 있습니다: {}", path.display());
    }
    Ok(text)
}

/// Normalized text of the license files of the package in `dir`.
///
/// The scan includes license files, COPYRIGHT and UNLICENSE texts, and SPDX texts under LICENSES/
/// at any depth, including when the package has a top-level license. A package may vendor code with its own license
/// (libmimalloc-sys's C library, ring's fiat-crypto, regex-syntax's Unicode tables). Not read: anything
/// inside `node_modules`, anything reached through a link, and files with a non-text extension. Names
/// are matched case-insensitively. Texts come in order of lower-cased path relative to `dir`; blank
/// files and repeats of a text the package already has are dropped.
pub fn read_license_texts(dir: &Path) -> Result<Vec<String>> {
    let mut texts: Vec<String> = Vec::new();
    for path in license_files(dir)? {
        let bytes = fs::read(&path)
            .with_context(|| format!("라이선스 파일을 읽지 못했습니다: {}", path.display()))?;
        // Extensionless helpers and binary payloads can also appear under LICENSES/.
        if bytes.starts_with(b"#!")
            || bytes
                .iter()
                .any(|&b| b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0c))
        {
            continue;
        }
        let text = normalize_text(&String::from_utf8_lossy(&bytes));
        if !text.is_empty() && !texts.contains(&text) {
            texts.push(text);
        }
    }
    Ok(texts)
}

/// The license files below `dir`, ordered by lower-cased relative path. `dir` itself may be a link (pnpm
/// links packages), but nothing below it is followed.
fn license_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let unreadable = |folder: &Path| format!("패키지 폴더를 읽지 못했습니다: {}", folder.display());
    let mut files = Vec::new();
    let mut folders = vec![(dir.to_path_buf(), String::new(), false)];
    while let Some((folder, relative, in_licenses)) = folders.pop() {
        for entry in fs::read_dir(&folder).with_context(|| unreadable(&folder))? {
            let entry = entry.with_context(|| unreadable(&folder))?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let key = format!("{relative}{name}");
            // `file_type` does not follow links: a linked folder or file is neither a folder nor a
            // regular file here, so only what really lies inside the package is looked at.
            let kind = entry.file_type().with_context(|| unreadable(&folder))?;
            if kind.is_dir() {
                if name != DEPENDENCY_FOLDER {
                    folders.push((
                        entry.path(),
                        format!("{key}/"),
                        in_licenses || name == "licenses",
                    ));
                }
            } else if kind.is_file() && is_license_name(&name, in_licenses) {
                files.push((key, entry.path()));
            }
        }
    }
    files.sort();
    Ok(files.into_iter().map(|(_, path)| path).collect())
}

/// True for a lower-cased file name that starts like a license file and is not code, data or a binary.
fn is_license_name(name: &str, in_licenses: bool) -> bool {
    let extension = Path::new(name).extension().and_then(|ext| ext.to_str());
    if extension.is_some_and(|ext| NOT_TEXT_EXTENSIONS.contains(&ext)) {
        return false;
    }
    if LICENSE_FILE_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
    {
        return true;
    }
    let named_notice = name.starts_with("copyright") || name.starts_with("unlicense");
    // REUSE packages use SPDX IDs (MIT, Apache-2.0, GPL-2.0-or-later) as the names of texts.
    (named_notice || in_licenses)
        && !name.starts_with('.')
        && extension.is_none_or(|ext| {
            matches!(ext, "txt" | "md" | "rst") || ext.starts_with(|c: char| c.is_ascii_digit())
        })
}

/// CRLF to LF, trailing whitespace trimmed, so the same license compares equal whatever its checkout.
pub fn normalize_text(raw: &str) -> String {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let lines: Vec<&str> = raw.lines().map(str::trim_end).collect();
    lines.join("\n").trim_matches('\n').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("file has a folder")).expect("create folders");
        fs::write(file, text).expect("write fixture file");
    }

    #[test]
    fn a_named_license_file_is_read_normalized_and_must_exist_and_not_be_blank() {
        let dir = tempfile::tempdir().expect("create folder");
        put(
            dir.path(),
            "LICENSE-Font.txt",
            "\u{feff}Copyright (c) NAVER \r\nSIL OFL 1.1 \r\n\r\n",
        );
        assert_eq!(
            read_license_file(&dir.path().join("LICENSE-Font.txt")).expect("read"),
            "Copyright (c) NAVER\nSIL OFL 1.1"
        );
        put(dir.path(), "blank.txt", " \r\n\r\n");
        assert!(read_license_file(&dir.path().join("blank.txt")).is_err());
        assert!(read_license_file(&dir.path().join("missing.txt")).is_err());
    }

    #[test]
    fn license_names_are_matched_case_insensitively_by_prefix() {
        let dir = tempfile::tempdir().expect("create package folder");
        for (name, text) in [
            ("LICENSE", "plain"),
            ("license-mit", "dashed lower case"),
            ("Licence.txt", "british spelling"),
            ("COPYING.LESSER", "copying"),
            ("NOTICE", "notice"),
            ("README.md", "not a license file"),
            ("UNLICENSE", "public domain dedication"),
            ("CopyRight.txt", "copyright terms"),
            ("licensing.md", "neither does this"),
        ] {
            fs::write(dir.path().join(name), text).expect("write license fixture");
        }
        // SPDX license texts can also be distributed in a LICENSES directory.
        fs::create_dir_all(dir.path().join("LICENSES")).expect("create folder");
        fs::write(dir.path().join("LICENSES/MIT.txt"), "inside a folder").expect("write nested");
        put(dir.path(), "LICENSES/src.rs", "fn not_a_license() {}");
        put(dir.path(), "LICENSES/render", "#!/bin/sh\nexit 0");
        put(dir.path(), "LICENSES/node_modules/dep/LICENSE", "not ours");
        fs::write(
            dir.path().join("LICENSES/blob"),
            [0x7f, b'E', b'L', b'F', 0],
        )
        .expect("binary");
        // A license below the top level is read too.
        fs::create_dir_all(dir.path().join("docs")).expect("create folder");
        fs::write(dir.path().join("docs/LICENSE"), "nested").expect("write nested");

        // Ordered by lower-cased path relative to the package folder.
        assert_eq!(
            read_license_texts(dir.path()).expect("scan"),
            [
                "copying",
                "copyright terms",
                "nested",
                "british spelling",
                "plain",
                "dashed lower case",
                "inside a folder",
                "notice",
                "public domain dedication"
            ]
        );
    }

    #[test]
    fn nested_licenses_are_read_at_any_depth_next_to_the_top_level_one() {
        // Like libmimalloc-sys: its own license plus the license of the C library it vendors, four
        // levels down. Both ship, so both are read.
        let vendored = tempfile::tempdir().expect("create package folder");
        put(vendored.path(), "LICENSE.txt", "wrapper license");
        put(
            vendored.path(),
            "c_src/mimalloc/v2/LICENSE",
            "vendored license",
        );
        assert_eq!(
            read_license_texts(vendored.path()).expect("scan"),
            ["vendored license", "wrapper license"]
        );

        // Like pretendard: nothing at the top level, the license is one folder down. Deeper counts too.
        let nested = tempfile::tempdir().expect("create package folder");
        put(nested.path(), "dist/LICENSE.txt", "font license");
        put(nested.path(), "a/b/c/d/e/NOTICE", "very deep");
        assert_eq!(
            read_license_texts(nested.path()).expect("scan"),
            ["very deep", "font license"]
        );

        // The same text in several folders is kept once.
        let repeated = tempfile::tempdir().expect("create package folder");
        for path in ["LICENSE", "v2/LICENSE", "v3/LICENSE"] {
            put(repeated.path(), path, "same text");
        }
        assert_eq!(
            read_license_texts(repeated.path()).expect("scan"),
            ["same text"]
        );

        // Nothing anywhere: the caller falls back to the declared SPDX expression.
        let none = tempfile::tempdir().expect("create package folder");
        put(none.path(), "src/lib.rs", "fn main() {}");
        assert!(read_license_texts(none.path()).expect("scan").is_empty());
    }

    #[test]
    fn ofl_files_count_and_node_modules_is_never_entered() {
        let fonts = tempfile::tempdir().expect("create package folder");
        put(fonts.path(), "LICENSE", "code license");
        put(fonts.path(), "OFL-1.1.txt", "top-level font license");
        put(fonts.path(), "fonts/OFL.txt", "open font license");
        // Other people's packages, at any depth and in any case.
        put(
            fonts.path(),
            "node_modules/LICENSE",
            "belongs to a dependency",
        );
        put(
            fonts.path(),
            "node_modules/dep/LICENSE",
            "belongs to a dependency",
        );
        put(
            fonts.path(),
            "dist/Node_Modules/dep/COPYING",
            "belongs to a dependency",
        );
        assert_eq!(
            read_license_texts(fonts.path()).expect("scan"),
            [
                "open font license",
                "code license",
                "top-level font license"
            ]
        );

        // A license only inside node_modules is a dependency's, never the package's.
        let only = tempfile::tempdir().expect("create package folder");
        put(
            only.path(),
            "node_modules/LICENSE",
            "belongs to a dependency",
        );
        put(
            only.path(),
            "lib/node_modules/dep/LICENSE",
            "belongs to a dependency",
        );
        assert!(read_license_texts(only.path()).expect("scan").is_empty());
    }

    #[test]
    fn code_data_and_binary_files_are_never_license_texts() {
        // Names that start like a license file but are source code, scripts, markup, data, binaries
        // or archives. Some of them exist in real packages (`licenses.js`, `license-update.mjs`).
        let not_text = [
            "license.rs",
            "licenses.js",
            "license.d.ts",
            "license.min.js",
            "license-update.mjs",
            "license.cjs",
            "LICENSE.TSX",
            "license.py",
            "license.go",
            "license.c",
            "license.h",
            "license.java",
            "license.sh",
            "license.ps1",
            "license.html",
            "licenses.htm",
            "licenses.xml",
            "license.svg",
            "licenses.json",
            "license.yaml",
            "license.toml",
            "license.csv",
            "license.css",
            "LICENSE.spdx",
            "license.js.map",
            "license.png",
            "license.pdf",
            "license.woff2",
            "license.tar.gz",
            "license.zip",
            "license.so",
            "license.dll",
            "license.wasm",
        ];
        // Real license texts, whatever their suffix: a version, a license name or a project name.
        let text = [
            "LICENSE",
            "LICENSE-APACHE-2.0",
            "LICENSE-Apache-2.0_WITH_LLVM-exception",
            "LICENSE.md",
            "LICENSE.txt",
            "LICENSE.rst",
            "LICENSE.bsd-3-clause",
            "LICENSE.httprouter",
            "COPYING.LIB",
            "NOTICE.txt",
            "OFL.txt",
            "license_header",
        ];
        for folder in ["", "src/", "a/b/c/"] {
            let dir = tempfile::tempdir().expect("create package folder");
            for name in not_text {
                put(dir.path(), &format!("{folder}{name}"), "never a license");
            }
            assert!(
                read_license_texts(dir.path()).expect("scan").is_empty(),
                "files in {folder:?} were taken as license text"
            );
            for name in text {
                put(
                    dir.path(),
                    &format!("{folder}{name}"),
                    &format!("text of {name}"),
                );
            }
            let mut found = read_license_texts(dir.path()).expect("scan");
            found.sort();
            let mut expected: Vec<String> = text.iter().map(|n| format!("text of {n}")).collect();
            expected.sort();
            assert_eq!(found, expected, "license texts in {folder:?}");
        }

        // A top level with only code files does not hide a real license further down.
        let nested = tempfile::tempdir().expect("create package folder");
        put(nested.path(), "license-update.mjs", "script");
        put(nested.path(), "docs/COPYING", "real nested license");
        assert_eq!(
            read_license_texts(nested.path()).expect("scan"),
            ["real nested license"]
        );
    }

    #[test]
    fn the_non_text_extension_list_is_lower_case_and_has_no_repeats() {
        let mut seen = std::collections::BTreeSet::new();
        for &extension in NOT_TEXT_EXTENSIONS {
            assert_eq!(
                extension,
                extension.to_lowercase(),
                "{extension} is not lower case"
            );
            assert!(!extension.starts_with('.'), "{extension} starts with a dot");
            assert!(seen.insert(extension), "{extension} is listed twice");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_license_files_and_folders_are_not_followed() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().expect("create folder outside the package");
        put(outside.path(), "secret.txt", "text outside the package");
        put(
            outside.path(),
            "linked/LICENSE",
            "license outside the package",
        );

        let package = tempfile::tempdir().expect("create package folder");
        put(package.path(), "LICENSE-MIT", "real license");
        // A link to a file, a link to a folder that holds a license, and a link to nothing.
        symlink(
            outside.path().join("secret.txt"),
            package.path().join("LICENSE"),
        )
        .expect("link a file");
        symlink(outside.path().join("linked"), package.path().join("vendor"))
            .expect("link a folder");
        symlink(
            outside.path().join("absent"),
            package.path().join("COPYING"),
        )
        .expect("link to nothing");
        assert_eq!(
            read_license_texts(package.path()).expect("scan"),
            ["real license"]
        );

        // The package folder itself may be a link (pnpm links packages): only what is below it is not followed.
        let alias = outside.path().join("alias");
        symlink(package.path(), &alias).expect("link the package folder");
        assert_eq!(read_license_texts(&alias).expect("scan"), ["real license"]);
    }

    #[test]
    fn identical_and_blank_license_files_are_kept_once() {
        let dir = tempfile::tempdir().expect("create package folder");
        fs::write(dir.path().join("LICENSE"), "same text\r\n").expect("write");
        fs::write(dir.path().join("LICENSE.md"), "same text   \n\n").expect("write");
        fs::write(dir.path().join("COPYING"), "  \n\n").expect("write");
        assert_eq!(read_license_texts(dir.path()).expect("scan"), ["same text"]);
    }

    #[test]
    fn license_text_that_is_not_utf8_is_kept_lossily() {
        let dir = tempfile::tempdir().expect("create package folder");
        fs::write(dir.path().join("LICENSE"), b"\xA9 2026 Someone\n").expect("write latin-1");
        assert_eq!(
            read_license_texts(dir.path()).expect("scan"),
            ["\u{fffd} 2026 Someone"]
        );
    }

    #[test]
    fn a_missing_package_folder_is_an_error() {
        let dir = tempfile::tempdir().expect("create folder");
        assert!(read_license_texts(&dir.path().join("absent")).is_err());
    }

    #[test]
    fn text_is_normalized_before_it_is_compared() {
        assert_eq!(
            normalize_text("\u{feff}\r\n MIT  \r\n\r\nline two\t\r\n\r\n"),
            " MIT\n\nline two"
        );
    }
}
