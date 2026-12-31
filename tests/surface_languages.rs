mod common;

use common::{bolis, json, write, write_bytes};
use tempfile::TempDir;

#[test]
fn surface_extracts_go_declarations_and_ignores_private_and_bodies() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        root,
        "pkg/api.go",
        r#"package api

// Comment ignored
const PublicConst int = 42
const privateConst = 1
const (
	GroupedA string = "a"
	groupedB        = "b"
)

var PublicVar = "hello"
var (
	GroupedVar int = 1
	hiddenVar      = 2
)

type Alias = string

type Embedded struct {
	Visible int
}

type Server[T any] struct {
	Embedded
	Host string
	port int
}

type Store interface {
	Embedded
	Get(id string) (string, error)
	secret() error
}

func NewServer(host string) *Server[int] {
	return &Server[int]{Host: host}
}

func helper() {}

func (s *Server[T]) Start() error {
	return nil
}

func (s *Server[T]) stop() {}
"#,
    );

    let out = bolis(root, &["skeleton", "pkg/api.go", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    let lines: Vec<&str> = value["files"][0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let joined = lines.join("\n");

    assert!(joined.contains("package api"), "{joined}");
    assert!(joined.contains("const PublicConst int"), "{joined}");
    assert!(joined.contains("const GroupedA string"), "{joined}");
    assert!(joined.contains("var PublicVar"), "{joined}");
    assert!(joined.contains("var GroupedVar int"), "{joined}");
    assert!(joined.contains("type Alias = string"), "{joined}");
    assert!(joined.contains("type Server[T any] struct"), "{joined}");
    assert!(joined.contains("Host string"), "{joined}");
    assert!(joined.contains("type Store interface"), "{joined}");
    assert!(joined.contains("Get(id string)"), "{joined}");
    assert!(joined.contains("func NewServer(host string)"), "{joined}");
    assert!(joined.contains("func (s *Server[T]) Start()"), "{joined}");

    assert!(!joined.contains("privateConst"), "{joined}");
    assert!(!joined.contains("groupedB"), "{joined}");
    assert!(!joined.contains("hiddenVar"), "{joined}");
    assert!(!joined.contains("port int"), "{joined}");
    assert!(!joined.contains("secret"), "{joined}");
    assert!(!joined.contains("helper"), "{joined}");
    assert!(!joined.contains("stop"), "{joined}");
    assert!(!joined.contains("Comment ignored"), "{joined}");
}

#[test]
fn surface_extracts_typescript_tsx_and_javascript() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(
        root,
        "web/service.ts",
        r#"// top comment
export type UserId = string;

export interface User {
  // field comment
  id: UserId;
  name: string;
}

export enum Role {
  Admin = "admin",
  Member = "member",
}

export abstract class BaseClient {
  public endpoint: string = "https://example.com";
  private secret: string = "x";
  protected token: string = "y";
  #internal = 1;
  static {
    console.log("init");
  }
  public fetch(id: UserId): Promise<User> {
    return Promise.resolve({ id, name: "a" });
  }
  private hide(): void {}
}

export function greet(user: User): string {
  return `hi ${user.name}`;
}

export const arrow = (x: number): number => x + 1;
export const version: string = "1.0.0";
export default function main(): void {
  console.log("main");
}
export { Role as UserRole } from "./other";

function privateHelper() {
  return 1;
}
"#,
    );

    write(
        root,
        "web/Button.tsx",
        r#"export interface ButtonProps {
  label: string;
}

export function Button(props: ButtonProps) {
  return <button>{props.label}</button>;
}
"#,
    );

    write(
        root,
        "web/util.mjs",
        r#"export function sum(a, b) {
  return a + b;
}
export const double = (n) => n * 2;
export class Counter {
  inc() {
    return 1;
  }
}
function internal() {}
"#,
    );

    let out = bolis(root, &["skeleton", "web", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    let files = value["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);

    let ts_lines = files
        .iter()
        .find(|f| f["path"] == "web/service.ts")
        .unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        ts_lines.contains("export type UserId = string"),
        "{ts_lines}"
    );
    assert!(ts_lines.contains("export interface User"), "{ts_lines}");
    assert!(ts_lines.contains("export enum Role"), "{ts_lines}");
    assert!(
        ts_lines.contains("export abstract class BaseClient"),
        "{ts_lines}"
    );
    assert!(ts_lines.contains("public endpoint: string"), "{ts_lines}");
    assert!(
        ts_lines.contains("public fetch(id: UserId): Promise<User>"),
        "{ts_lines}"
    );
    assert!(
        ts_lines.contains("export function greet(user: User): string"),
        "{ts_lines}"
    );
    assert!(
        ts_lines.contains("export const arrow = (x: number): number"),
        "{ts_lines}"
    );
    assert!(
        ts_lines.contains("export const version: string"),
        "{ts_lines}"
    );
    assert!(
        ts_lines.contains("export default function main(): void"),
        "{ts_lines}"
    );
    assert!(
        ts_lines.contains("export { Role as UserRole } from \"./other\""),
        "{ts_lines}"
    );
    assert!(!ts_lines.contains("secret"), "{ts_lines}");
    assert!(!ts_lines.contains("token"), "{ts_lines}");
    assert!(!ts_lines.contains("#internal"), "{ts_lines}");
    assert!(!ts_lines.contains("hide"), "{ts_lines}");
    assert!(!ts_lines.contains("privateHelper"), "{ts_lines}");
    assert!(!ts_lines.contains("https://example.com"), "{ts_lines}");

    let tsx_lines = files
        .iter()
        .find(|f| f["path"] == "web/Button.tsx")
        .unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        tsx_lines.contains("export interface ButtonProps"),
        "{tsx_lines}"
    );
    assert!(
        tsx_lines.contains("export function Button(props: ButtonProps)"),
        "{tsx_lines}"
    );
    assert!(!tsx_lines.contains("<button>"), "{tsx_lines}");

    let js_lines = files.iter().find(|f| f["path"] == "web/util.mjs").unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(js_lines.contains("export function sum(a, b)"), "{js_lines}");
    assert!(js_lines.contains("export const double = (n)"), "{js_lines}");
    assert!(js_lines.contains("export class Counter"), "{js_lines}");
    assert!(!js_lines.contains("internal"), "{js_lines}");
}

#[test]
fn surface_extracts_rust_and_zig_declarations() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(
        root,
        "lib/mod.rs",
        r#"pub mod sub;
mod hidden_mod;

pub const LIMIT: usize = 100;
pub static NAME: &str = "bolis";
pub type Alias = Vec<String>;

pub struct Named {
    pub visible: u32,
    secret: u32,
}

pub struct Tuple(pub String, i32);
pub struct Unit;

pub union Bits {
    pub raw: u32,
    hidden: f32,
}

pub enum State {
    Ready,
    Done(u32),
}

pub trait Runner {
    const KIND: &'static str;
    fn run(&self) -> bool;
}

pub fn top(x: i32) -> i32 {
    x + 1
}

fn private_fn() {}

impl Named {
    pub const ZERO: u32 = 0;
    pub fn value(&self) -> u32 {
        self.visible
    }
    fn private_method(&self) -> u32 {
        self.secret
    }
}

impl Runner for Named {
    const KIND: &'static str = "named";
    fn run(&self) -> bool {
        true
    }
}

impl Unit {
    fn only_private(&self) {}
}
"#,
    );

    write(
        root,
        "zig/core.zig",
        r#"pub const Version: u32 = 1;
pub var counter: usize = 0;
const private_const = 99;

pub const Point = struct {
    x: i32 = 0,
    y: i32 = 0,

    pub fn sum(self: Point) i32 {
        return self.x + self.y;
    }

    fn hidden(self: Point) i32 {
        return self.x;
    }
};

pub const Kind = enum {
    a,
    b,
};

pub fn add(a: i32, b: i32) i32 {
    return a + b;
}

fn internalAdd(a: i32, b: i32) i32 {
    return a + b;
}
"#,
    );

    let out = bolis(
        root,
        &["skeleton", "lib/mod.rs", "zig/core.zig", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    let files = value["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);

    let rs_lines = files.iter().find(|f| f["path"] == "lib/mod.rs").unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rs_lines.contains("pub mod sub"), "{rs_lines}");
    assert!(rs_lines.contains("pub const LIMIT: usize"), "{rs_lines}");
    assert!(rs_lines.contains("pub static NAME: &str"), "{rs_lines}");
    assert!(
        rs_lines.contains("pub type Alias = Vec<String>"),
        "{rs_lines}"
    );
    assert!(
        rs_lines.contains("pub struct Named { pub visible: u32 }"),
        "{rs_lines}"
    );
    assert!(
        rs_lines.contains("pub struct Tuple (pub String)"),
        "{rs_lines}"
    );
    assert!(rs_lines.contains("pub struct Unit"), "{rs_lines}");
    assert!(
        rs_lines.contains("pub union Bits { pub raw: u32 }"),
        "{rs_lines}"
    );
    assert!(
        rs_lines.contains("pub enum State { Ready; Done(u32) }"),
        "{rs_lines}"
    );
    assert!(rs_lines.contains("pub trait Runner"), "{rs_lines}");
    assert!(rs_lines.contains("pub fn top(x: i32) -> i32"), "{rs_lines}");
    assert!(rs_lines.contains("impl Named"), "{rs_lines}");
    assert!(
        rs_lines.contains("pub fn value(&self) -> u32"),
        "{rs_lines}"
    );
    assert!(rs_lines.contains("impl Runner for Named"), "{rs_lines}");
    assert!(!rs_lines.contains("hidden_mod"), "{rs_lines}");
    assert!(!rs_lines.contains("secret"), "{rs_lines}");
    assert!(!rs_lines.contains("private_fn"), "{rs_lines}");
    assert!(!rs_lines.contains("private_method"), "{rs_lines}");
    assert!(!rs_lines.contains("only_private"), "{rs_lines}");

    let zig_lines = files.iter().find(|f| f["path"] == "zig/core.zig").unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(zig_lines.contains("pub const Version: u32"), "{zig_lines}");
    assert!(zig_lines.contains("pub var counter: usize"), "{zig_lines}");
    assert!(
        zig_lines.contains("pub const Point = struct"),
        "{zig_lines}"
    );
    assert!(
        zig_lines.contains("pub fn sum(self: Point) i32"),
        "{zig_lines}"
    );
    assert!(zig_lines.contains("pub const Kind = enum"), "{zig_lines}");
    assert!(
        zig_lines.contains("pub fn add(a: i32, b: i32) i32"),
        "{zig_lines}"
    );
    assert!(!zig_lines.contains("private_const"), "{zig_lines}");
    assert!(!zig_lines.contains("hidden"), "{zig_lines}");
    assert!(!zig_lines.contains("internalAdd"), "{zig_lines}");
}

#[test]
fn skeleton_reports_line_numbers_and_splits_zig_containers() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(
        root,
        "zig/router.zig",
        r#"// header comment
pub const Router = struct {
    host: []const u8,
    port: u16,

    pub fn init(host: []const u8) Router {
        return .{ .host = host, .port = 0 };
    }

    pub fn feedHostBytes(self: *Router, bytes: []const u8) void {
        _ = self;
        _ = bytes;
    }

    pub fn pushBlocked(self: *Router) bool {
        _ = self;
        return false;
    }
};
"#,
    );
    write(
        root,
        "go/api.go",
        "package api\n\nfunc Exported(x int) int {\n\treturn x\n}\n",
    );
    write(
        root,
        "docs/project/zig.md",
        "---\nwatches:\n  - \"zig/**\"\nhash_mode: surface\n---\n# Zig\n",
    );

    let out = bolis(
        root,
        &[
            "skeleton",
            "zig/router.zig",
            "go/api.go",
            "--format",
            "json",
        ],
    );
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    let files = value["files"].as_array().unwrap();
    let zig_lines = files
        .iter()
        .find(|f| f["path"] == "zig/router.zig")
        .unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        zig_lines[0], "L2: pub const Router = struct {",
        "{zig_lines:?}"
    );
    assert!(
        zig_lines.contains(&"L3:   host: []const u8"),
        "{zig_lines:?}"
    );
    assert!(zig_lines.contains(&"L4:   port: u16"), "{zig_lines:?}");
    assert!(
        zig_lines.contains(&"L6:   pub fn init(host: []const u8) Router"),
        "{zig_lines:?}"
    );
    assert!(
        zig_lines.contains(&"L10:   pub fn feedHostBytes(self: *Router, bytes: []const u8) void"),
        "{zig_lines:?}"
    );
    assert!(
        zig_lines.contains(&"L15:   pub fn pushBlocked(self: *Router) bool"),
        "{zig_lines:?}"
    );
    assert!(zig_lines.contains(&"L19: }"), "{zig_lines:?}");
    assert!(
        !zig_lines.iter().any(|line| line.contains("; pub fn")),
        "{zig_lines:?}"
    );

    let go_lines = files.iter().find(|f| f["path"] == "go/api.go").unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        go_lines,
        vec!["L1: package api", "L3: func Exported(x int) int"],
        "{go_lines:?}"
    );

    // Line numbers are display metadata and do not change surface hashes.
    assert_eq!(
        bolis(root, &["stamp", "docs/project/zig.md"]).status.code(),
        Some(0)
    );
    write(
        root,
        "zig/router.zig",
        r#"// moved down by comments

// another comment
pub const Router = struct {
    host: []const u8,
    port: u16,

    pub fn init(host: []const u8) Router {
        return .{ .host = host, .port = 0 };
    }

    pub fn feedHostBytes(self: *Router, bytes: []const u8) void {
        _ = self;
        _ = bytes;
    }

    pub fn pushBlocked(self: *Router) bool {
        _ = self;
        return false;
    }
};
"#,
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(0));
}

#[test]
fn surface_parse_error_and_binary_handling() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(root, "src/broken.go", "package broken\nfunc Bad( {\n");
    write_bytes(root, "src/data.bin", &[0x00, 0x01, 0x02, 0xff]);
    write(
        root,
        "docs/project/surface.md",
        "---\nwatches:\n  - \"src/**\"\nhash_mode: surface\n---\n# Surface\n",
    );
    write(
        root,
        "docs/project/raw.md",
        "---\nwatches:\n  - \"src/data.bin\"\nhash_mode: raw\n---\n# Raw\n",
    );

    // Check warns on syntax_error and falls back to raw hashing while skipping binary in surface mode.
    let out = bolis(
        root,
        &["check", "docs/project/surface.md", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(1));
    let value = json(&out);
    assert_eq!(value["docs"][0]["status"], "uninitialized");
    assert_eq!(value["docs"][0]["matched_files"], 1);
    assert_eq!(value["warnings"][0]["code"], "syntax_error");

    // Raw mode hashes binary files cleanly.
    assert_eq!(
        bolis(root, &["stamp", "docs/project/raw.md"]).status.code(),
        Some(0)
    );
    assert_eq!(
        bolis(root, &["check", "docs/project/raw.md"]).status.code(),
        Some(0)
    );
    write_bytes(root, "src/data.bin", &[0x00, 0x01, 0x02, 0xfe]);
    assert_eq!(
        bolis(root, &["check", "docs/project/raw.md"]).status.code(),
        Some(1)
    );

    // Skeleton reports raw fallback for broken syntax and skips binary.
    let out = bolis(root, &["skeleton", "src/**", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["files"][0]["path"], "src/broken.go");
    assert_eq!(value["files"][0]["fallback"], true);
    assert_eq!(value["warnings"][0]["code"], "syntax_error");
    assert_eq!(value["skipped"][0]["path"], "src/data.bin");
    assert_eq!(value["skipped"][0]["reason"], "binary");

    // --paths-only omits binary files and supports JSON + --max-lines.
    let out = bolis(
        root,
        &["skeleton", "src", "--paths-only", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["paths"].as_array().unwrap().len(), 1);
    assert_eq!(value["paths"][0], "src/broken.go");
}

#[test]
fn surface_extracts_ts_deferred_and_default_exports_and_detects_signature_changes() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(
        root,
        "web/deferred.ts",
        r#"type Id = string;
interface Opts {
  retries: number;
}
class Worker {
  public start(id: Id): void {
    console.log(id);
  }
  private secret(): void {}
}
function compute(a: number): string {
  return String(a);
}
const format = (s: string): string => s.trim();
function unusedPrivate(x: number): number {
  return x;
}
function entry(opts: Opts): boolean {
  return opts.retries > 0;
}

export { compute, format as fmt, Worker, Opts, Id };
export default entry;
"#,
    );
    write(
        root,
        "docs/project/web.md",
        "---\nwatches:\n  - \"web/**\"\nhash_mode: surface\n---\n# Web\n",
    );

    let out = bolis(root, &["skeleton", "web/deferred.ts", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let joined = json(&out)["files"][0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");

    assert!(
        joined.contains("function compute(a: number): string"),
        "{joined}"
    );
    assert!(
        joined.contains("const format = (s: string): string"),
        "{joined}"
    );
    assert!(
        joined.contains("class Worker { public start(id: Id): void }"),
        "{joined}"
    );
    assert!(
        joined.contains("interface Opts { retries: number }"),
        "{joined}"
    );
    assert!(joined.contains("type Id = string"), "{joined}");
    assert!(
        joined.contains("function entry(opts: Opts): boolean"),
        "{joined}"
    );
    assert!(!joined.contains("unusedPrivate"), "{joined}");
    assert!(!joined.contains("secret"), "{joined}");
    assert!(!joined.contains("console.log"), "{joined}");

    // Stamp and verify body-only changes stay fresh, while signature changes trigger stale.
    assert_eq!(
        bolis(root, &["stamp", "docs/project/web.md"]).status.code(),
        Some(0)
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(0));

    write(
        root,
        "web/deferred.ts",
        r#"type Id = string;
interface Opts {
  retries: number;
}
class Worker {
  public start(id: Id): void {
    console.log("changed body", id);
  }
  private secret(): void {
    console.log("private change");
  }
}
function compute(a: number): string {
  return `v=${a}`;
}
const format = (s: string): string => s.toUpperCase();
function unusedPrivate(x: string): string {
  return x;
}
function entry(opts: Opts): boolean {
  return opts.retries >= 0;
}

export { compute, format as fmt, Worker, Opts, Id };
export default entry;
"#,
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(0));

    // Change signature of deferred-exported `compute` -> must become stale.
    write(
        root,
        "web/deferred.ts",
        r#"type Id = string;
interface Opts {
  retries: number;
}
class Worker {
  public start(id: Id): void {
    console.log("changed body", id);
  }
  private secret(): void {}
}
function compute(a: string): string {
  return a;
}
const format = (s: string): string => s.toUpperCase();
function entry(opts: Opts): boolean {
  return opts.retries >= 0;
}

export { compute, format as fmt, Worker, Opts, Id };
export default entry;
"#,
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(1));
}

#[test]
fn surface_extracts_commonjs_module_exports_and_exports_properties() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(
        root,
        "cjs/obj.cjs",
        r#"function parse(input) {
  return input.trim();
}
const format = (x) => String(x);
class Runner {
  run(arg) {
    return arg;
  }
}
function hiddenHelper() {
  return 42;
}

module.exports = {
  parse,
  fmt: format,
  Runner,
  inline: (a, b) => a + b,
};
"#,
    );

    write(
        root,
        "cjs/named.js",
        r#"function main(a) {
  return a;
}
exports.run = function (x, y) {
  return x + y;
};
exports.main = main;
module.exports.ping = (host) => host;
function unexported() {}
"#,
    );

    write(
        root,
        "docs/project/cjs.md",
        "---\nwatches:\n  - \"cjs/**\"\nhash_mode: surface\n---\n# CJS\n",
    );

    let out = bolis(root, &["skeleton", "cjs", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let files = json(&out)["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 2);

    let obj_lines = files.iter().find(|f| f["path"] == "cjs/obj.cjs").unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(obj_lines.contains("function parse(input)"), "{obj_lines}");
    assert!(obj_lines.contains("const format = (x)"), "{obj_lines}");
    assert!(
        obj_lines.contains("class Runner { run(arg) }"),
        "{obj_lines}"
    );
    assert!(obj_lines.contains("inline: (a, b)"), "{obj_lines}");
    assert!(!obj_lines.contains("hiddenHelper"), "{obj_lines}");
    assert!(!obj_lines.contains("input.trim"), "{obj_lines}");

    let named_lines = files.iter().find(|f| f["path"] == "cjs/named.js").unwrap()["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        named_lines.contains("exports.run = (x, y)"),
        "{named_lines}"
    );
    assert!(named_lines.contains("function main(a)"), "{named_lines}");
    assert!(
        named_lines.contains("module.exports.ping = (host)"),
        "{named_lines}"
    );
    assert!(!named_lines.contains("unexported"), "{named_lines}");
    assert!(!named_lines.contains("return x + y"), "{named_lines}");

    assert_eq!(
        bolis(root, &["stamp", "docs/project/cjs.md"]).status.code(),
        Some(0)
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(0));

    // Changing parameter list of CJS-exported `parse` triggers stale.
    write(
        root,
        "cjs/obj.cjs",
        r#"function parse(input, strict) {
  return strict ? input.trim() : input;
}
const format = (x) => String(x);
class Runner {
  run(arg) {
    return arg;
  }
}

module.exports = {
  parse,
  fmt: format,
  Runner,
  inline: (a, b) => a + b,
};
"#,
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(1));
}

#[test]
fn surface_extracts_rust_inline_pub_mod_and_ignores_private_mod() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(
        root,
        "rs/lib.rs",
        r#"pub mod api {
    pub struct Item {
        pub id: u32,
        secret: u32,
    }

    pub fn build(id: u32) -> Item {
        Item { id, secret: 0 }
    }

    fn private_inner() {}

    pub mod nested {
        pub fn deep() -> bool {
            true
        }
    }
}

mod private_mod {
    pub fn invisible_outside() {}
}
"#,
    );
    write(
        root,
        "docs/project/rs.md",
        "---\nwatches:\n  - \"rs/**\"\nhash_mode: surface\n---\n# Rust\n",
    );

    let out = bolis(root, &["skeleton", "rs/lib.rs", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let joined = json(&out)["files"][0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n");

    assert!(joined.contains("pub mod api"), "{joined}");
    assert!(
        joined.contains("pub struct Item { pub id: u32 }"),
        "{joined}"
    );
    assert!(joined.contains("pub fn build(id: u32) -> Item"), "{joined}");
    assert!(
        joined.contains("pub mod nested { pub fn deep() -> bool }"),
        "{joined}"
    );
    assert!(!joined.contains("secret"), "{joined}");
    assert!(!joined.contains("private_inner"), "{joined}");
    assert!(!joined.contains("invisible_outside"), "{joined}");

    assert_eq!(
        bolis(root, &["stamp", "docs/project/rs.md"]).status.code(),
        Some(0)
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(0));

    // Changing signature inside inline pub mod triggers stale.
    write(
        root,
        "rs/lib.rs",
        r#"pub mod api {
    pub struct Item {
        pub id: u32,
        secret: u32,
    }

    pub fn build(id: u64) -> Item {
        Item { id: id as u32, secret: 0 }
    }

    pub mod nested {
        pub fn deep() -> bool {
            true
        }
    }
}
"#,
    );
    assert_eq!(bolis(root, &["check"]).status.code(), Some(1));
}
