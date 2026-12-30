#!/usr/bin/env python3
"""Architecture fitness checks for ichigo-installer. Pure stdlib, no cargo, runs in well under a second.

Each rule guards a contract written down in docs/CONTRACTS.md. Run `python3 build-aux/check-contracts.py`
(CI does); exit status 1 lists every violation with file:line. `--self-test` proves each rule can fail.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src"

# Layers: a module may import only modules of its own layer or below.
# 0 leaf contracts -> 1 infrastructure -> 2 engines/managers
CORE = {"layout", "version", "validate", "error", "fsutil", "hash", "progress", "state", "dirty",
        "journal", "ledger", "localfile", "preload", "game", "http", "download", "archive", "exclusive", "method"}
BACKENDS = {"chunked", "indexed", "delta", "extras"}
# backend -> backends it may NOT import (siblings stay independent)
FORBIDDEN_SIBLINGS = {name: BACKENDS - {name} for name in BACKENDS}
# Literals that are part of the on-disk format: only layout.rs may spell them.
DISK_LITERALS = ['".ichigo-installing"', '".ichigo-version"', '"config.ini"', '"downloading"', '"patching"',
                 '"repairing"', '".ichigo-chunked"', '".ichigo-indexed"', '".dirty"', '"journal-"',
                 '".ichigo-extra-"', '".ichigo-preload"', '"READY"', '"target-version"',
                 '"complete-version"']


def code_only(line):
    """A line without string literals and `//` comments, so rules do not match prose or messages."""
    return re.sub(r'"(?:[^"\\]|\\.)*"', '""', line).split("//")[0]


def rust_files(src=None):
    return sorted((src or SRC).rglob("*.rs"))


def top_module(path, src=None):
    rel = path.relative_to(src or SRC)
    if rel.parts[0] == "bin":
        return None
    name = rel.parts[0]
    return name[:-3] if name.endswith(".rs") else name


def production_lines(text):
    """(line number, line) outside `#[cfg(test)]` modules (they always sit at the end of a file)."""
    out = []
    for number, line in enumerate(text.split("\n"), 1):
        if line.strip() == "#[cfg(test)]":
            break
        out.append((number, line))
    return out


def check_orphans(src):
    """Every .rs file under src/ is reachable from lib.rs (an orphan is dead code that is never compiled)."""
    declared = {src / "lib.rs"}
    declared.update(src.glob("bin/*.rs"))
    changed = True
    while changed:
        changed = False
        for file in list(declared):
            base = file.parent if file.name in ("lib.rs", "mod.rs") or file.parent.name == "bin" else file.parent / file.stem
            for match in re.finditer(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+(\w+)\s*;", file.read_text(), re.M):
                for candidate in (base / f"{match.group(1)}.rs", base / match.group(1) / "mod.rs"):
                    if candidate.exists() and candidate not in declared:
                        declared.add(candidate)
                        changed = True
    return [f"orphan: {f.relative_to(src.parent)} is not reachable from lib.rs (dead, never compiled)"
            for f in rust_files(src) if f not in declared]


def check_layers(src):
    """Core never imports a backend; backends never import each other."""
    errors = []
    for file in rust_files(src):
        module = top_module(file, src)
        if module is None:
            continue
        for number, line in production_lines(file.read_text()):
            for match in re.finditer(r"\bcrate::(\w+)", line.split("//")[0]):
                target = match.group(1)
                if module in CORE and target in BACKENDS:
                    errors.append(f"layer: {file.relative_to(src.parent)}:{number}: core module `{module}` depends on backend `{target}`")
                if module in FORBIDDEN_SIBLINGS and target in FORBIDDEN_SIBLINGS[module]:
                    errors.append(f"layer: {file.relative_to(src.parent)}:{number}: backend `{module}` depends on sibling backend `{target}`")
    return errors


def check_disk_literals(src):
    """On-disk names are spelled only in layout.rs."""
    errors = []
    for file in rust_files(src):
        if file.name == "layout.rs":
            continue
        for number, line in production_lines(file.read_text()):
            code = line.split("//")[0]
            for literal in DISK_LITERALS:
                if literal in code:
                    errors.append(f"disk-literal: {file.relative_to(src.parent)}:{number}: {literal} belongs in layout.rs")
    return errors


def check_unwrap(src):
    """No `.unwrap()` in production code."""
    errors = []
    for file in rust_files(src):
        for number, line in production_lines(file.read_text()):
            if ".unwrap()" in line.split("//")[0]:
                errors.append(f"unwrap: {file.relative_to(src.parent)}:{number}: production code must not unwrap")
    return errors


def check_module_docs(src):
    """Every src file starts with a `//!` saying what it owns."""
    errors = []
    for file in rust_files(src):
        first = file.read_text().lstrip().split("\n", 1)[0]
        if not first.startswith("//!"):
            errors.append(f"module-docs: {file.relative_to(src.parent)} must start with a `//!` doc")
    return errors


# Process-wide state is a side effect every module shares, so each one is listed and justified.
ALLOWED_STATICS = {
    ("fsutil.rs", "TEMP_ID"): "unique temp file names",
    ("exclusive.rs", "REGISTRY"): "one writer per (directory, slot)",
}


def check_ambient_state(src):
    """Every process-wide `static` is listed and justified (ALLOWED_STATICS, docs/EFFECTS.md)."""
    errors = []
    for file in rust_files(src):
        rel = str(file.relative_to(src))
        for number, line in production_lines(file.read_text()):
            match = re.match(r"\s*(?:pub(?:\([a-z]+\))?\s+)?static\s+(?:mut\s+)?(\w+)", line)
            if match and (rel, match.group(1)) not in ALLOWED_STATICS:
                errors.append(f"ambient-state: src/{rel}:{number}: static `{match.group(1)}` is not in ALLOWED_STATICS (document it in docs/EFFECTS.md)")
    return errors


def check_spawn_guard(src):
    """A bare `tokio::spawn` outlives the operation that started it unless it is held by a guard."""
    errors = []
    for file in rust_files(src):
        for number, line in production_lines(file.read_text()):
            code = line.split("//")[0]
            if "tokio::spawn(" in code and "AbortOnDrop(" not in code and "set.spawn" not in code:
                errors.append(f"spawn-guard: {file.relative_to(src.parent)}:{number}: wrap `tokio::spawn` in AbortOnDrop")
    return errors


def check_layers_complete(src):
    """A module that is in neither set escapes the layering rules, so every one must be classified."""
    known = CORE | BACKENDS | {"lib"}
    return [f"layers-complete: src/{top_module(f, src)}* is in neither CORE nor BACKENDS (classify it in check-contracts.py and docs/CONTRACTS.md)"
            for f in rust_files(src) if top_module(f, src) not in known | {None}]


# Files that are already large may not grow; shrinking one lowers its ceiling by hand.
SIZE_CEILING = 600
SIZE_EXCEPTIONS = {"delta.rs": 1500, "chunked/engine.rs": 1150, "indexed/mod.rs": 1050, "indexed/segments.rs": 600}


def check_file_size(src):
    """Files may not grow past their ceiling (600 lines, or a recorded exception)."""
    errors = []
    for file in rust_files(src):
        rel = str(file.relative_to(src))
        limit = SIZE_EXCEPTIONS.get(rel, SIZE_CEILING)
        lines = len(file.read_text().split("\n"))
        if lines > limit:
            errors.append(f"file-size: src/{rel} has {lines} lines (limit {limit}); split it or record why in docs/DECISIONS.md")
    return errors


def check_agent_entry(src):
    """AGENTS.md is the entry point: short, pointing at the validation command and the other docs."""
    root = src.parent
    errors = []
    agents, claude = root / "AGENTS.md", root / "CLAUDE.md"
    if not agents.exists():
        return ["agent-entry: AGENTS.md is missing"]
    text = agents.read_text()
    if len(text.split("\n")) > 100:
        errors.append("agent-entry: AGENTS.md is over 100 lines; an entry file must stay readable in one go")
    for needle in ("build-aux/check.sh", "docs/CONTRACTS.md", "docs/CHANGING.md", "docs/DECISIONS.md", "docs/EFFECTS.md", "docs/STATE_MACHINES.md"):
        if needle not in text:
            errors.append(f"agent-entry: AGENTS.md does not mention {needle}")
    if not claude.exists() or "AGENTS.md" not in claude.read_text():
        errors.append("agent-entry: CLAUDE.md must exist and point to AGENTS.md")
    return errors


def check_tests_documented(src):
    """Every tests/*.rs has a `//!` and an entry in the test map of docs/CHANGING.md."""
    errors = []
    root = src.parent
    changing = (root / "docs" / "CHANGING.md")
    mapped = changing.read_text() if changing.exists() else ""
    for file in sorted((root / "tests").glob("*.rs")):
        if not file.read_text().lstrip().startswith("//!"):
            errors.append(f"tests-documented: tests/{file.name} must start with a `//!` saying what it pins")
        if f"tests/{file.name}" not in mapped:
            errors.append(f"tests-mapped: tests/{file.name} is missing from the test map in docs/CHANGING.md")
    return errors


def check_doc_links(src):
    """Backticked repo paths in the agent-facing docs must exist, so the docs cannot silently rot."""
    root = src.parent
    errors = []
    docs = [root / "AGENTS.md", root / "docs" / "CONTRACTS.md", root / "docs" / "CHANGING.md",
            root / "docs" / "EFFECTS.md", root / "docs" / "DECISIONS.md", root / "docs" / "FITNESS.md"]
    pattern = re.compile(r"`((?:src|tests|docs|build-aux|patches)/[A-Za-z0-9_./-]+?)`")
    for doc in docs:
        if not doc.exists():
            continue
        for number, line in enumerate(doc.read_text().split("\n"), 1):
            for match in pattern.finditer(line):
                target = match.group(1).rstrip(".")
                if "*" in target or "<" in target:
                    continue
                if not (root / target).exists():
                    errors.append(f"doc-links: {doc.name}:{number}: `{target}` does not exist")
    return errors


def check_no_cycles(src):
    """Modules form a DAG: a cycle means nobody can say which of the two is the lower layer."""
    graph = {}
    for file in rust_files(src):
        module = top_module(file, src)
        if module is None or module == "lib":
            continue
        edges = graph.setdefault(module, set())
        for _, line in production_lines(file.read_text()):
            for match in re.finditer(r"\bcrate::(\w+)", line.split("//")[0]):
                if match.group(1) != module:
                    edges.add(match.group(1))
    state, stack, errors = {}, [], []

    def visit(node):
        state[node] = 1
        stack.append(node)
        for nxt in sorted(graph.get(node, ())):
            if state.get(nxt) == 1:
                cycle = stack[stack.index(nxt):] + [nxt]
                errors.append("no-cycles: " + " -> ".join(cycle) + " (move what they share into a lower module)")
            elif nxt not in state:
                visit(nxt)
        stack.pop()
        state[node] = 2

    for node in sorted(graph):
        if node not in state:
            visit(node)
    return errors


# External crate -> the only top-level modules that may use it. Crates not listed (tokio, tracing,
# std) are unrestricted. A new use of a confined crate elsewhere is a decision, not an accident.
CRATE_HOMES = {
    "reqwest": {"http", "download", "error"},
    "ichigo_patcher": {"delta"},
    "prost": {"chunked", "delta"},
    "liblzma": {"archive"}, "flate2": {"archive"}, "tar": {"archive"}, "zip": {"archive"},
    "zstd": {"archive", "chunked", "delta"},
    "sha2": {"hash"},
    "md5": {"hash", "chunked", "indexed", "delta"},
    "serde": {"indexed", "extras"}, "serde_json": {"indexed", "extras"},
    "libc": {"fsutil"},
    "thiserror": {"error"},
}


def check_external_crates(src):
    """Confined crates (reqwest, prost, zip...) are used only by their home modules."""
    errors = []
    names = "|".join(CRATE_HOMES)
    for file in rust_files(src):
        module = top_module(file, src)
        if module is None:
            continue
        for number, line in production_lines(file.read_text()):
            for match in re.finditer(rf"(?<![\w:])({names})::", code_only(line)):
                if module not in CRATE_HOMES[match.group(1)]:
                    errors.append(f"external-crates: {file.relative_to(src.parent)}:{number}: `{match.group(1)}` may only be used in {sorted(CRATE_HOMES[match.group(1)])}")
    return errors


def check_unsafe(src):
    """`unsafe` lives only in fsutil.rs (the statvfs call) and every block says why it is sound."""
    errors = []
    for file in rust_files(src):
        lines = production_lines(file.read_text())
        for index, (number, line) in enumerate(lines):
            code = code_only(line)
            if re.search(r"\bunsafe\s*(\{|fn\b|impl\b|trait\b)", code):
                if file.name != "fsutil.rs":
                    errors.append(f"unsafe: {file.relative_to(src.parent)}:{number}: unsafe is confined to fsutil.rs")
                elif not any("SAFETY:" in lines[k][1] for k in range(max(0, index - 3), index + 1)):
                    errors.append(f"unsafe: {file.relative_to(src.parent)}:{number}: add a `// SAFETY:` comment")
    return errors


def check_no_host_effects(src):
    """No host binaries (Flatpak-friendly) and no stray console output in the library."""
    errors = []
    pattern = re.compile(r"\b(process::Command|Command::new|println!|eprintln!|dbg!|todo!|unimplemented!)")
    for file in rust_files(src):
        if top_module(file, src) is None:
            continue
        for number, line in production_lines(file.read_text()):
            match = pattern.search(code_only(line))
            if match:
                errors.append(f"host-effects: {file.relative_to(src.parent)}:{number}: `{match.group(1)}` is not allowed in the library (use `tracing`, never spawn host binaries)")
    return errors


# Tests that guard an invariant from AGENTS.md. Deleting or ignoring one must be a visible decision.
CRITICAL_TESTS = {
    "src/layout.rs": ["names_are_stable", "relative_paths_cannot_escape"],
    "src/error.rs": ["every_error_has_the_category_its_documentation_promises"],
    "src/dirty.rs": ["a_resume_keeps_the_shortcut_but_another_release_loses_it"],
    "src/journal.rs": ["a_journal_resumes_only_for_the_same_header"],
    "src/preload.rs": ["the_preload_status_follows_the_life_cycle"],
    "src/exclusive.rs": ["the_same_key_waits_and_another_name_does_not"],
    "src/validate.rs": ["urls_need_an_http_scheme_and_a_rest"],
    "tests/contracts.rs": ["staging_directories_count_as_unfinished_work",
                           "an_invalid_job_fails_before_any_request_or_disk_write"],
    "tests/engines_offline.rs": ["chunked_second_run_is_free_and_a_pending_update_to_another_release_hashes_again",
                                 "indexed_second_run_is_free_and_a_pending_update_to_another_release_hashes_again",
                                 "chunked_repair_prunes_files_the_new_manifest_no_longer_lists",
                                 "indexed_prune_dirs_drop_unlisted_files_and_nothing_outside_them",
                                 "indexed_a_game_that_patched_itself_past_the_release_keeps_its_saved_dir",
                                 "indexed_prune_and_preserve_paths_cannot_leave_the_game_folder"],
    "tests/game_and_progress.rs": ["the_install_marker_makes_a_game_resumable_until_it_is_finished"],
    "tests/archive.rs": ["tar_entries_outside_the_destination_are_skipped",
                         "zip_entries_outside_the_destination_are_skipped"],
}


def check_critical_tests(src):
    """Tests that guard AGENTS.md invariants exist, run, and are not #[ignore]d."""
    root = src.parent
    errors = []
    for path, names in CRITICAL_TESTS.items():
        file = root / path
        text = file.read_text() if file.exists() else ""
        lines = text.split("\n")
        for name in names:
            index = next((i for i, l in enumerate(lines) if re.match(rf"\s*(async )?fn {name}\b", l)), None)
            if index is None:
                errors.append(f"critical-tests: {path}: test `{name}` is missing (it guards an invariant in AGENTS.md; replace it, do not drop it)")
                continue
            above = [l.strip() for l in lines[max(0, index - 3):index]]
            if not any(l in ("#[test]", "#[tokio::test]") for l in above):
                errors.append(f"critical-tests: {path}: `{name}` is not a #[test]")
            if any(l.startswith("#[ignore") for l in above):
                errors.append(f"critical-tests: {path}: `{name}` is #[ignore]d")
    for file in rust_files(src) + sorted((root / "tests").glob("*.rs")):
        for number, line in enumerate(file.read_text().split("\n"), 1):
            if line.strip().startswith("#[ignore"):
                errors.append(f"critical-tests: {file.relative_to(root)}:{number}: #[ignore] hides a test; fix or delete it")
    return errors


# Direct dependencies are a decision: adding one grows the build, the audit surface and the Flatpak sources.
ALLOWED_DEPS = {"tokio", "reqwest", "sha2", "tar", "flate2", "liblzma", "zstd", "zip", "thiserror",
                "tracing", "libc", "md-5", "prost", "ichigo-patcher", "serde", "serde_json", "tempfile"}


def check_dependencies(src):
    """Direct dependencies are an explicit list; git dependencies are pinned by rev."""
    root = src.parent
    manifest = root / "Cargo.toml"
    if not manifest.exists():
        return ["dependencies: Cargo.toml not found"]
    errors, section = [], None
    for number, line in enumerate(manifest.read_text().split("\n"), 1):
        stripped = line.strip()
        if stripped.startswith("["):
            section = stripped
            continue
        if section in ("[dependencies]", "[dev-dependencies]", "[build-dependencies]"):
            match = re.match(r"([A-Za-z0-9_-]+)\s*=", stripped)
            if match and match.group(1) not in ALLOWED_DEPS:
                errors.append(f"dependencies: Cargo.toml:{number}: new dependency `{match.group(1)}`; add it to ALLOWED_DEPS here and record why in docs/DECISIONS.md")
            if match and "git =" in stripped and (match.group(1) != "ichigo-patcher" or "rev =" not in stripped):
                errors.append(f"dependencies: Cargo.toml:{number}: git dependencies must be pinned by `rev` (only ichigo-patcher is allowed)")
    if not (root / "Cargo.lock").exists():
        errors.append("dependencies: Cargo.lock must be committed (CI builds with --locked)")
    return errors


API_SNAPSHOT = "docs/public-api.txt"


def public_api(src):
    """One normalised line per public item (signatures, fields, enum variants, derives, re-exports)
    of every file reachable through `pub mod`. A deliberately rough, rustc-free approximation of
    `cargo public-api`: it errs on the side of reporting, and `--bless-api` accepts a change."""
    def is_public_module(file):
        if file.name == "lib.rs":
            return True
        parent = file.parent / "mod.rs" if file.name != "mod.rs" and file.parent != src else src / "lib.rs"
        if file.parent == src:
            parent = src / "lib.rs"
        name = file.parent.name if file.name == "mod.rs" else file.stem
        if file.name == "mod.rs":
            parent = file.parent.parent / "mod.rs" if file.parent.parent != src else src / "lib.rs"
        if not parent.exists():
            return False
        if not re.search(rf"^pub mod {name};", parent.read_text(), re.M):
            return False
        return parent.name == "lib.rs" or is_public_module(parent)

    out = []
    for file in rust_files(src):
        if top_module(file, src) is None or not is_public_module(file):
            continue
        rel = str(file.relative_to(src))
        lines = [l for _, l in production_lines(file.read_text())]
        context, attrs, index = None, [], 0
        while index < len(lines):
            raw = lines[index]
            stripped = raw.strip()
            index += 1
            if raw and not raw[0].isspace() and not stripped.startswith(("//", "#[", "}", "///")):
                context = " ".join(stripped.split()).rstrip("{ ").strip() if stripped.startswith(("impl", "pub trait", "pub enum", "pub struct", "trait")) else None
            if stripped.startswith(("#[derive", "#[non_exhaustive", "#[repr")):
                attrs.append(stripped)
                continue
            if stripped.startswith("#[") or stripped.startswith("//"):
                continue
            if stripped.startswith("pub ") and not stripped.startswith("pub("):
                statement = stripped
                while (statement.count("(") > statement.count(")") or
                       not statement.endswith(("{", ";", ","))) and index < len(lines):
                    statement += " " + lines[index].strip()
                    index += 1
                text = " ".join(statement.split())
                text = re.sub(r",\s*\)", ")", text)
                text = re.sub(r"\(\s+", "(", text)
                text = re.sub(r"\{$", "", text).rstrip()
                text = re.sub(r"^(pub struct \w+(?:<[^>]*>)?)\((?!pub )[^)]*\)", r"\1(..)", text)
                prefix = (" ".join(attrs) + " ") if attrs else ""
                scope = f"[{context}] " if context and not text.startswith(("pub struct", "pub enum", "pub trait")) else ""
                out.append(f"{rel}: {scope}{prefix}{text}")
                if text.startswith("pub enum"):
                    depth = 1
                    while index < len(lines) and depth > 0:
                        body = lines[index].strip()
                        index += 1
                        if body.startswith(("//", "#[")) or not body:
                            continue
                        depth += body.count("{") - body.count("}")
                        if depth > 0:
                            out.append(f"{rel}: [{text}] {' '.join(body.split())}")
            attrs = []
    return out


def check_public_api(src):
    """The public API only changes on purpose: any difference from docs/public-api.txt fails."""
    snapshot = src.parent / API_SNAPSHOT
    current = public_api(src)
    if not snapshot.exists():
        return [f"public-api: {API_SNAPSHOT} is missing; create it with `python3 build-aux/check-contracts.py --bless-api`"]
    expected = snapshot.read_text().rstrip("\n").split("\n")
    if expected == current:
        return []
    import difflib
    diff = [l for l in difflib.unified_diff(expected, current, "recorded", "current", lineterm="", n=0)
            if not l.startswith(("---", "+++", "@@"))]
    shown = diff[:12] + ([f"... and {len(diff) - 12} more"] if len(diff) > 12 else [])
    return ["public-api: the public API changed (- recorded, + current):"] + ["    " + l for l in shown] + [
        "    If intended: run `python3 build-aux/check-contracts.py --bless-api`, review the diff of "
        f"{API_SNAPSHOT}, and say in the change that the API changed (removals and signature changes break the launcher)."]


# Vendor and franchise names say nothing about behaviour.
VENDOR_NAMES = re.compile(r"sophon|kuro|ldiff|hoyo|wuthering|genshin|star ?rail|zenless|honkai|silver ?palace|yostar", re.I)


def check_vendor_neutral(src):
    """Code, tests and docs name behaviour, never publishers or franchises."""
    root = src.parent
    files = [root / name for name in ("README.md", "AGENTS.md", "CLAUDE.md", "Cargo.toml")]
    for folder in ("src", "tests", "docs", "build-aux", ".github"):
        files += sorted(f for f in (root / folder).rglob("*") if f.is_file() and "__pycache__" not in f.parts)
    errors = []
    for file in files:
        if not file.exists() or file.name == "check-contracts.py":
            continue
        for number, line in enumerate(file.read_text(errors="ignore").split("\n"), 1):
            match = VENDOR_NAMES.search(line)
            if match:
                errors.append(f"vendor-neutral: {file.relative_to(root)}:{number}: `{match.group(0)}` names a vendor; describe the behaviour")
    return errors


RULES = [check_orphans, check_layers, check_disk_literals, check_unwrap, check_module_docs,
         check_ambient_state, check_spawn_guard, check_layers_complete, check_file_size,
         check_agent_entry, check_tests_documented, check_doc_links, check_no_cycles,
         check_external_crates, check_unsafe, check_no_host_effects, check_critical_tests,
         check_dependencies, check_public_api, check_vendor_neutral]


def run(src):
    errors = []
    for rule in RULES:
        errors.extend(rule(src))
    return errors


def self_test():
    """Copy the repo, inject one violation per rule, and require each rule to catch its own."""
    import shutil
    import tempfile

    def prepend(path, extra):
        return lambda root: (root / path).write_text("//! mutated\n" + extra + "\n" + (root / path).read_text())

    def create(path, text):
        return lambda root: (root / path).write_text(text)

    def replace(path, old, new):
        return lambda root: (root / path).write_text((root / path).read_text().replace(old, new))

    def append(path, text):
        return lambda root: (root / path).write_text((root / path).read_text() + text)

    mutations = {
        "check_orphans": create("src/orphan.rs", "//! x\n"),
        "check_layers": prepend("src/version.rs", "use crate::chunked::engine::WORK_DIR;"),
        "check_disk_literals": prepend("src/version.rs", 'const X: &str = ".ichigo-version";'),
        "check_unwrap": prepend("src/version.rs", "fn f() { Some(1).unwrap(); }"),
        "check_module_docs": create("src/nodoc.rs", "fn f() {}\n"),
        "check_ambient_state": prepend("src/version.rs", "static HIDDEN: u8 = 0;"),
        "check_spawn_guard": prepend("src/version.rs", "fn f() { let _h = tokio::spawn(async {}); }"),
        "check_layers_complete": create("src/newmod.rs", "//! x\n"),
        "check_file_size": prepend("src/version.rs", "\n" * 700),
        "check_agent_entry": replace("AGENTS.md", "docs/EFFECTS.md", "docs/E.md"),
        "check_tests_documented": create("tests/undocumented.rs", "fn f() {}\n"),
        "check_doc_links": append("docs/CONTRACTS.md", "\nSee `src/does_not_exist.rs`.\n"),
        "check_no_cycles": prepend("src/http.rs", "use crate::download::DownloadSpec;"),
        "check_external_crates": prepend("src/version.rs", "use reqwest::Client;"),
        "check_unsafe": prepend("src/version.rs", "fn f() { unsafe { } }"),
        "check_no_host_effects": prepend("src/version.rs", 'fn f() { println!("x"); }'),
        "check_critical_tests": replace("src/layout.rs", "fn names_are_stable", "fn names_are_unchecked"),
        "check_dependencies": replace("Cargo.toml", "[dependencies]\n", "[dependencies]\nrand = \"0.8\"\n"),
        "check_public_api": prepend("src/version.rs", "pub fn sneaky() {}"),
        "check_vendor_neutral": prepend("src/version.rs", "// Genshin only"),
    }
    failures = 0
    for rule in RULES:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("src", "tests", "docs"):
                shutil.copytree(ROOT / name, root / name)
            for name in ("AGENTS.md", "CLAUDE.md", "Cargo.toml", "Cargo.lock"):
                shutil.copy(ROOT / name, root / name)
            if rule.__name__ not in mutations:
                print(f"self-test FAILED: no mutation defined for {rule.__name__}")
                failures += 1
                continue
            mutations[rule.__name__](root)
            if not rule(root / "src"):
                print(f"self-test FAILED: {rule.__name__} did not catch its mutation")
                failures += 1
    print("self-test: all rules can fail" if not failures else f"self-test: {failures} rule(s) are toothless")
    return failures


if __name__ == "__main__":
    args = sys.argv[1:]
    if "--self-test" in args:
        sys.exit(1 if self_test() else 0)
    if "--bless-api" in args:
        (ROOT / API_SNAPSHOT).write_text("\n".join(public_api(SRC)) + "\n")
        print(f"{API_SNAPSHOT} updated ({len(public_api(SRC))} items). Review the diff before committing.")
        sys.exit(0)
    if "--list" in args:
        for rule in RULES:
            print(f"{rule.__name__[len('check_'):]:22} {(rule.__doc__ or '').strip().splitlines()[0] if rule.__doc__ else ''}")
        sys.exit(0)
    selected = RULES
    if "--only" in args:
        wanted = args[args.index("--only") + 1]
        selected = [r for r in RULES if r.__name__ == f"check_{wanted}"]
        if not selected:
            print(f"unknown rule {wanted!r}; see --list")
            sys.exit(2)
    problems = [p for rule in selected for p in rule(SRC)]
    for problem in problems:
        print(problem)
    print(f"check-contracts: {len(problems)} violation(s), {len(selected)} rules")
    sys.exit(1 if problems else 0)

