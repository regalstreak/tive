//! What kind of file something is, by its name: which icon it gets, in which
//! color, and how its text is colored. The same table draws all apps;
//! `scripts/share-icons.py` copies it to those for phones.

/// Whether a computer runs a file of this name when it is opened, instead of showing it.
pub fn is_run(name: &str) -> bool {
    const RUN: &str = "app command tool terminal workflow action scpt scptd applescript pkg mpkg dmg jar sh bash zsh \
        fish exe com bat cmd ps1 psm1 msi msix msu scr pif cpl vbs vbe js jse wsf wsh hta reg lnk url inf chm desktop \
        appimage deb rpm run py pyw pyz rb pl php fileloc inetloc webloc mobileconfig prefpane";
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_lowercase());
    // Without an ending, the system looks at what may be run.
    ending.is_none_or(|ending| RUN.split_whitespace().any(|run| run == ending))
}

/// Names or endings, in lower case; the icon; its color, as in [`TINTS`].
#[rustfmt::skip]
pub const KINDS: &[(&str, &str, &str)] = &[
    ("rs", "file-rust", "orange"),
    ("ts mts cts", "file-ts", "blue"),
    ("js mjs cjs", "file-js", "yellow"),
    ("tsx jsx", "file-react", "sky"),
    ("py pyi pyw", "file-python", "blue"),
    ("ipynb", "file-book", "orange"),
    ("swift", "file-swift", "orange"),
    ("kt kts", "file-kotlin", "purple"),
    ("go go.mod go.sum", "file-go", "sky"),
    ("java jar gradle", "file-java", "red"),
    ("c h m", "file-c", "blue"),
    ("cc cpp cxx hpp hh hxx mm", "file-cpp", "purple"),
    ("rb erb gemspec gemfile rakefile podfile", "file-ruby", "red"),
    ("cs fs vb lua dart ex exs erl hs scala clj zig nim jl r pl asm s wasm wat metal glsl wgsl", "code", "purple"),
    ("php", "code", "purple"),
    ("html htm xhtml xml plist xib storyboard", "code", "orange"),
    ("vue", "code", "green"),
    ("svelte astro", "code", "orange"),
    ("css scss sass less styl", "file-css", "sky"),
    ("json jsonc json5 jsonl ndjson", "file-data", "yellow"),
    ("yaml yml toml", "file-data", "purple"),
    ("md mdx markdown", "file-markdown", "blue"),
    ("txt rtf log out adoc rst tex", "file-text", "grey"),
    ("pdf doc docx pages odt epub", "file-page", "red"),
    ("ppt pptx key", "chart", "orange"),
    ("csv tsv xls xlsx numbers parquet", "file-table", "green"),
    ("sql sqlite sqlite3 db duckdb prisma", "file-database", "sky"),
    ("sh bash zsh fish ps1 bat cmd command makefile justfile procfile", "terminal", "green"),
    ("dockerfile containerfile .dockerignore docker-compose.yml docker-compose.yaml compose.yml compose.yaml", "file-docker", "blue"),
    (".gitignore .gitattributes .gitmodules .gitkeep diff patch", "branch", "orange"),
    ("package.json cargo.toml pyproject.toml package.swift composer.json", "tool", "green"),
    ("lock package-lock.json pnpm-lock.yaml bun.lockb", "file-lock", "grey"),
    ("env .env .env.local .env.example pem key.pem crt cer p12 keystore pub", "file-key", "yellow"),
    ("license licence copying notice", "shield", "grey"),
    ("ini conf cfg config editorconfig properties xcconfig pbxproj service .npmrc .nvmrc .prettierrc .eslintrc", "sliders", "grey"),
    ("png jpg jpeg gif webp ico icns bmp tiff heic heif avif svg psd ai sketch fig", "image", "purple"),
    ("mp4 mov m4v webm mkv avi", "file-video", "pink"),
    ("mp3 wav m4a aac flac ogg opus aiff mid", "music", "pink"),
    ("ttf otf woff woff2 ttc", "file-font", "red"),
    ("zip tar gz tgz bz2 xz zst 7z rar dmg pkg deb rpm iso apk ipa aab", "archive", "yellow"),
];

/// The colors of icons: in the dark, and in the light.
pub const TINTS: &[(&str, u32, u32)] = &[
    ("grey", 0x8e8e96, 0x6e6e73),
    ("blue", 0x5aa9ff, 0x1f6feb),
    ("sky", 0x4fcfe0, 0x0b8a9e),
    ("green", 0x5fd38d, 0x1a8f4c),
    ("yellow", 0xf2c14e, 0xb07c00),
    ("orange", 0xff9f5a, 0xd9620f),
    ("red", 0xff7d72, 0xd4342c),
    ("pink", 0xff82ac, 0xd6306a),
    ("purple", 0xb79aff, 0x7a4fe0),
];

/// The icon of a file and the name of its color.
pub fn kind(path: &str) -> (&'static str, &'static str) {
    let name = name(path);
    let find = |wanted: &str| {
        let row = KINDS.iter().find(|(names, ..)| names.split(' ').any(|name| name == wanted));
        row.map(|(_, icon, tint)| (*icon, *tint))
    };
    // The whole name says more than its ending, and a longer ending more than a shorter one.
    let endings = name.match_indices('.').map(|(ix, _)| &name[ix + 1..]);
    std::iter::once(&*name).chain(endings).find_map(find).unwrap_or(("file", "grey"))
}

fn name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_lowercase()
}

/// What to color its text as.
pub fn language(path: &str) -> String {
    let name = name(path);
    match &*name {
        "dockerfile" | "containerfile" => "dockerfile".into(),
        "makefile" | "justfile" => "make".into(),
        "gemfile" | "rakefile" | "podfile" => "ruby".into(),
        ".zshrc" | ".bashrc" | ".profile" | ".zprofile" | ".bash_profile" | ".gitignore" | ".dockerignore" => {
            "sh".into()
        }
        name if name.starts_with(".env") => "sh".into(),
        "cargo.lock" => "toml".into(),
        name => name.rsplit_once('.').map_or(String::new(), |(_, ending)| ending.to_owned()),
    }
}

/// Whether it is written to be read as a page rather than as code.
pub fn is_page(path: &str) -> bool {
    matches!(&*language(path), "md" | "markdown" | "mdx")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_name_comes_before_its_ending() {
        assert_eq!(kind("src/main.rs"), ("file-rust", "orange"));
        assert_eq!(kind("web/package.json"), ("tool", "green"));
        assert_eq!(kind("web/tsconfig.json"), ("file-data", "yellow"));
        assert_eq!(kind("Dockerfile"), ("file-docker", "blue"));
        assert_eq!(kind("a/.env.local"), ("file-key", "yellow"));
        assert_eq!(kind("Cargo.lock"), ("file-lock", "grey"));
        assert_eq!(kind("PHOTO.JPG").0, "image");
        assert_eq!(kind("what.is-this"), ("file", "grey"));
        assert_eq!(kind("no-ending").0, "file");
    }

    #[test]
    fn every_kind_has_a_color() {
        for (names, _, tint) in KINDS {
            assert!(TINTS.iter().any(|(name, ..)| name == tint), "{names}");
        }
    }

    #[test]
    fn some_names_are_languages() {
        assert_eq!([language("x/Makefile"), language("a.TS"), language("LICENSE")], ["make", "ts", ""]);
        assert!(is_page("README.md") && !is_page("a.rs"));
    }
}
