//! Languages we recognise, and what the highlighter needs to know about each.

use std::path::Path;

pub struct Lang {
    /// Also the LSP `languageId`.
    pub id: &'static str,
    pub name: &'static str,
    pub exts: &'static [&'static str],
    pub files: &'static [&'static str],
    pub line_comment: &'static [&'static str],
    pub block_comment: Option<(&'static str, &'static str)>,
    /// Quote characters for single-line strings.
    pub quotes: &'static str,
    /// Delimiters of strings that may span lines.
    pub multiline: &'static [&'static str],
    pub keywords: &'static str,
    pub constants: &'static str,
}

const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));
const JS_KW: &str = "as async await break case catch class const continue debugger default delete do else export extends finally for from function get if import in instanceof let new of return set static super switch this throw try typeof var void while with yield";
const TS_KW: &str = "abstract as asserts async await break case catch class const continue debugger declare default delete do else enum export extends finally for from function get if implements import in infer instanceof interface is keyof let namespace new of override private protected public readonly return satisfies set static super switch this throw try type typeof var void while with yield any boolean number string symbol unknown never object bigint";
const JS_CONST: &str = "true false null undefined NaN Infinity";

macro_rules! lang {
    ($id:literal, $name:literal, $exts:expr, $files:expr, $lc:expr, $bc:expr, $q:literal, $ml:expr, $kw:expr, $c:expr) => {
        Lang { id: $id, name: $name, exts: &$exts, files: &$files, line_comment: &$lc, block_comment: $bc, quotes: $q, multiline: &$ml, keywords: $kw, constants: $c }
    };
}

pub static LANGS: &[Lang] = &[
    lang!("plaintext", "Plain text", ["txt", "log"], [], [], None, "", [], "", ""),
    lang!("typescript", "TypeScript", ["ts", "mts", "cts"], [], ["//"], C_BLOCK, "\"'", ["`"], TS_KW, JS_CONST),
    lang!("typescriptreact", "TypeScript React", ["tsx"], [], ["//"], C_BLOCK, "\"'", ["`"], TS_KW, JS_CONST),
    lang!("javascript", "JavaScript", ["js", "mjs", "cjs"], [], ["//"], C_BLOCK, "\"'", ["`"], JS_KW, JS_CONST),
    lang!("javascriptreact", "JavaScript React", ["jsx"], [], ["//"], C_BLOCK, "\"'", ["`"], JS_KW, JS_CONST),
    lang!("python", "Python", ["py", "pyi", "pyw"], ["SConstruct"], ["#"], None, "\"'", ["\"\"\"", "'''"],
        "and as assert async await break case class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return try type while with yield self cls", "True False None"),
    lang!("java", "Java", ["java"], [], ["//"], C_BLOCK, "\"'", ["\"\"\""],
        "abstract assert boolean break byte case catch char class const continue default do double else enum extends final finally float for goto if implements import instanceof int interface long native new non-sealed package permits private protected public record return sealed short static strictfp super switch synchronized this throw throws transient try var void volatile while yield", "true false null"),
    lang!("ruby", "Ruby", ["rb", "rake", "gemspec", "ru"], ["Gemfile", "Rakefile", "Vagrantfile"], ["#"], Some(("=begin", "=end")), "", ["\"", "'", "`"],
        "alias and attr_accessor attr_reader attr_writer begin break case class def defined? do else elsif end ensure extend for if in include module next not or private protected public raise redo require require_relative rescue retry return self super then undef unless until when while yield", "true false nil"),
    lang!("rust", "Rust", ["rs"], [], ["//"], C_BLOCK, "", ["\""],
        "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait type union unsafe use where while bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize", "true false"),
    lang!("go", "Go", ["go"], [], ["//"], C_BLOCK, "\"'", ["`"],
        "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var any bool byte error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32 uint64 uintptr", "true false nil iota"),
    lang!("c", "C", ["c", "h"], [], ["//"], C_BLOCK, "\"'", [],
        "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while bool size_t #include #define #if #ifdef #ifndef #else #elif #endif #pragma #undef #error", "true false NULL"),
    lang!("cpp", "C++", ["cpp", "cc", "cxx", "hpp", "hh", "hxx", "ipp"], [], ["//"], C_BLOCK, "\"'", [],
        "alignas alignof auto bool break case catch char class co_await co_return co_yield concept const consteval constexpr constinit continue decltype default delete do double else enum explicit export extern final float for friend goto if inline int long mutable namespace new noexcept operator override private protected public requires return short signed sizeof static static_assert static_cast struct switch template this throw try typedef typeid typename union unsigned using virtual void volatile while size_t #include #define #if #ifdef #ifndef #else #elif #endif #pragma #undef #error", "true false nullptr NULL"),
    lang!("csharp", "C#", ["cs"], [], ["//"], C_BLOCK, "\"'", ["\"\"\""],
        "abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern finally fixed float for foreach get goto if implicit in init int interface internal is lock long namespace new object operator out override params partial private protected public readonly record ref return sealed set short sizeof static string struct switch this throw try typeof uint ulong unsafe ushort using var virtual void volatile where while yield", "true false null"),
    lang!("php", "PHP", ["php"], [], ["//", "#"], C_BLOCK, "", ["\"", "'"],
        "abstract and array as break callable case catch class clone const continue declare default do echo else elseif empty enum extends final finally fn for foreach function global goto if implements include include_once instanceof insteadof interface isset list match namespace new or print private protected public readonly require require_once return static switch throw trait try unset use var while xor yield", "true false null"),
    lang!("kotlin", "Kotlin", ["kt", "kts"], [], ["//"], C_BLOCK, "\"'", ["\"\"\""],
        "abstract as break by class companion const constructor continue data do else enum final for fun if import in infix init inline interface internal is lateinit object open operator out override package private protected public return sealed super suspend this throw try typealias val var when where while", "true false null"),
    lang!("swift", "Swift", ["swift"], [], ["//"], C_BLOCK, "\"", ["\"\"\""],
        "actor as associatedtype async await break case catch class continue default defer deinit do else enum extension fallthrough fileprivate final for func guard if import in init inout internal is lazy let mutating open operator override private protocol public repeat rethrows return self Self static struct subscript super switch throw throws try typealias var weak where while", "true false nil"),
    lang!("lua", "Lua", ["lua"], [], ["--"], Some(("--[[", "]]")), "\"'", [],
        "and break do else elseif end for function goto if in local not or repeat return then until while", "true false nil"),
    lang!("zig", "Zig", ["zig"], [], ["//"], None, "\"'", [],
        "align allowzero and anyframe anytype asm async await break callconv catch comptime const continue defer else enum errdefer error export extern fn for if inline noalias or orelse packed pub resume return struct suspend switch test threadlocal try union unreachable usingnamespace var volatile while", "true false null undefined"),
    lang!("shellscript", "Shell", ["sh", "bash", "zsh"], [".bashrc", ".zshrc", ".profile"], ["#"], None, "", ["\"", "'"],
        "break case continue do done elif else esac exit export fi for function if in local readonly return select set shift source then trap unset until while", "true false"),
    lang!("powershell", "PowerShell", ["ps1", "psm1"], [], ["#"], Some(("<#", "#>")), "\"'", [],
        "begin break catch class continue data do dynamicparam else elseif end enum exit filter finally for foreach function if in param process return switch throw trap try until using while", "$true $false $null"),
    lang!("sql", "SQL", ["sql"], [], ["--"], C_BLOCK, "\"", ["'"],
        "add all alter and as asc begin between by case check column commit constraint create cross database default delete desc distinct drop else end exists foreign from full group having if in index inner insert into is join key left like limit not on or order outer primary references right rollback select set table then transaction union unique update values view when where with ADD ALL ALTER AND AS ASC BEGIN BETWEEN BY CASE CHECK COLUMN COMMIT CONSTRAINT CREATE CROSS DATABASE DEFAULT DELETE DESC DISTINCT DROP ELSE END EXISTS FOREIGN FROM FULL GROUP HAVING IF IN INDEX INNER INSERT INTO IS JOIN KEY LEFT LIKE LIMIT NOT ON OR ORDER OUTER PRIMARY REFERENCES RIGHT ROLLBACK SELECT SET TABLE THEN TRANSACTION UNION UNIQUE UPDATE VALUES VIEW WHEN WHERE WITH", "null true false NULL TRUE FALSE"),
    lang!("html", "HTML", ["html", "htm", "xhtml"], [], [], Some(("<!--", "-->")), "", ["\"", "'"], "", ""),
    lang!("xml", "XML", ["xml", "svg", "xsd", "xsl", "plist", "csproj"], [], [], Some(("<!--", "-->")), "", ["\"", "'"], "", ""),
    lang!("css", "CSS", ["css"], [], [], C_BLOCK, "\"'", [], "@media @import @keyframes @font-face @supports @layer @container @property", "inherit initial unset none auto"),
    lang!("scss", "SCSS", ["scss"], [], ["//"], C_BLOCK, "\"'", [], "@media @import @use @forward @mixin @include @extend @function @return @if @else @for @each @while @keyframes @font-face @supports", "inherit initial unset none auto true false null"),
    lang!("less", "Less", ["less"], [], ["//"], C_BLOCK, "\"'", [], "@media @import @plugin @keyframes", "inherit initial unset none auto"),
    lang!("json", "JSON", ["json", "webmanifest"], [".prettierrc", ".eslintrc"], [], None, "\"", [], "", "true false null"),
    lang!("jsonc", "JSON with comments", ["jsonc"], ["tsconfig.json", "jsconfig.json"], ["//"], C_BLOCK, "\"", [], "", "true false null"),
    lang!("yaml", "YAML", ["yaml", "yml"], [], ["#"], None, "\"'", [], "", "true false null yes no on off"),
    lang!("toml", "TOML", ["toml"], ["Cargo.lock"], ["#"], None, "\"'", ["\"\"\"", "'''"], "", "true false"),
    lang!("ini", "INI", ["ini", "cfg", "conf", "properties", "env", "desktop"], [".gitconfig", ".editorconfig", ".env"], ["#", ";"], None, "\"", [], "", "true false"),
    lang!("dockerfile", "Dockerfile", ["dockerfile"], ["Dockerfile", "Containerfile"], ["#"], None, "\"'", [],
        "ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL ONBUILD RUN SHELL STOPSIGNAL USER VOLUME WORKDIR", ""),
    lang!("makefile", "Makefile", ["mk"], ["Makefile", "makefile", "GNUmakefile"], ["#"], None, "\"'", [], "ifeq ifneq ifdef ifndef else endif include define endef export override", ""),
    lang!("markdown", "Markdown", ["md", "markdown"], [], [], None, "", [], "", ""),
];

impl Lang {
    pub fn plain() -> &'static Lang {
        &LANGS[0]
    }

    pub fn for_path(path: &Path, first_line: &str) -> &'static Lang {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let ext = path.extension().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        if let Some(l) = LANGS.iter().find(|l| l.files.contains(&name)) {
            return l;
        }
        if let Some(l) = LANGS.iter().find(|l| !ext.is_empty() && l.exts.contains(&ext.as_str())) {
            return l;
        }
        if first_line.starts_with("#!") {
            for (needle, id) in [("python", "python"), ("ruby", "ruby"), ("node", "javascript"), ("sh", "shellscript"), ("php", "php")] {
                if first_line.contains(needle) {
                    return LANGS.iter().find(|l| l.id == id).unwrap();
                }
            }
        }
        Lang::plain()
    }
}
