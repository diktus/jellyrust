#!/usr/bin/env python3
"""Recursively bundles libmpv and all non-system dylib dependencies into JellyRust.app/Contents/Frameworks.

Rewrites LC_ID_DYLIB and LC_LOAD_DYLIB to @rpath/<name>, removes Homebrew rpaths,
ad-hoc codesigns every dylib and executable for Apple Silicon, and verifies zero
remaining references to /opt/homebrew or /usr/local.
"""

from __future__ import annotations

import os
import shutil
import stat
import subprocess
import sys
from collections import deque
from pathlib import Path

SYSTEM_PREFIXES = (
    "/System/",
    "/usr/lib/",
)

FALLBACK_SEARCH_DIRS = [
    "/opt/homebrew/lib",
    "/opt/homebrew/opt/mpv/lib",
    "/opt/homebrew/opt/ffmpeg/lib",
    "/usr/local/lib",
]


def run(cmd: list[str], check: bool = True) -> subprocess.CompletedProcess[str]:
    res = subprocess.run(cmd, text=True, capture_output=True)
    if check and res.returncode != 0:
        raise RuntimeError(
            f"Command failed ({res.returncode}): {' '.join(cmd)}\n"
            f"stdout:\n{res.stdout}\nstderr:\n{res.stderr}"
        )
    return res


def get_otool_deps(mach_o: Path) -> list[str]:
    out = run(["otool", "-L", str(mach_o)]).stdout.splitlines()
    deps: list[str] = []
    # Skip first line (file header). For dylibs, line 2 may be the dylib's own LC_ID_DYLIB.
    own_id = get_dylib_id(mach_o)
    for line in out[1:]:
        stripped = line.strip()
        if not stripped:
            continue
        dep = stripped.split(" (", 1)[0].strip()
        if own_id and dep == own_id:
            continue
        deps.append(dep)
    return deps


def get_dylib_id(mach_o: Path) -> str | None:
    out = run(["otool", "-D", str(mach_o)]).stdout.splitlines()
    if len(out) >= 2:
        return out[1].strip() or None
    return None


def get_rpaths(mach_o: Path) -> list[str]:
    out = run(["otool", "-l", str(mach_o)]).stdout.splitlines()
    rpaths: list[str] = []
    in_rpath = False
    for line in out:
        s = line.strip()
        if s == "cmd LC_RPATH":
            in_rpath = True
        elif in_rpath and s.startswith("path "):
            rp = s[len("path "):].split(" (offset", 1)[0].strip()
            rpaths.append(rp)
            in_rpath = False
    return rpaths


def is_system_lib(dep: str) -> bool:
    return any(dep.startswith(prefix) for prefix in SYSTEM_PREFIXES)


def resolve_dep_path(dep: str, source_mach_o: Path, rpaths: list[str]) -> Path:
    if dep.startswith("/"):
        p = Path(dep)
        if p.exists():
            return p.resolve()

    if dep.startswith("@loader_path/"):
        rel = dep[len("@loader_path/"):]
        cand = (source_mach_o.parent / rel)
        if cand.exists():
            return cand.resolve()

    if dep.startswith("@executable_path/"):
        rel = dep[len("@executable_path/"):]
        cand = (source_mach_o.parent / rel)
        if cand.exists():
            return cand.resolve()

    if dep.startswith("@rpath/"):
        rel = dep[len("@rpath/"):]
        for rp in rpaths:
            if rp.startswith("@loader_path"):
                base = source_mach_o.parent / rp[len("@loader_path"):].lstrip("/")
            elif rp.startswith("@executable_path"):
                base = source_mach_o.parent / rp[len("@executable_path"):].lstrip("/")
            else:
                base = Path(rp)
            cand = base / rel
            if cand.exists():
                return cand.resolve()

    basename = os.path.basename(dep)
    for d in FALLBACK_SEARCH_DIRS:
        cand = Path(d) / basename
        if cand.exists():
            return cand.resolve()

    # Last resort: search /opt/homebrew/opt/*/lib/<basename>
    hb_opt = Path("/opt/homebrew/opt")
    if hb_opt.exists():
        for cand in hb_opt.glob(f"*/lib/{basename}"):
            if cand.exists():
                return cand.resolve()

    raise FileNotFoundError(
        f"Cannot resolve dylib dependency '{dep}' required by {source_mach_o}"
    )


def make_writable(path: Path) -> None:
    mode = path.stat().st_mode
    path.chmod(mode | stat.S_IWUSR)


def bundle_app(app_dir: Path) -> None:
    main_bin = app_dir / "Contents" / "MacOS" / "JellyRustMac"
    frameworks_dir = app_dir / "Contents" / "Frameworks"
    if not main_bin.exists():
        raise FileNotFoundError(f"Main binary not found: {main_bin}")
    frameworks_dir.mkdir(parents=True, exist_ok=True)

    # Map canonical real source Path -> (bundled Path in Frameworks, canonical filename)
    copied: dict[Path, Path] = {}
    # Also remember original source path for each bundled dylib so @loader_path resolves accurately
    bundled_to_orig: dict[Path, Path] = {}

    queue: deque[tuple[Path, Path]] = deque()
    queue.append((main_bin, main_bin))

    # Track dependency rewrites to apply: target_file -> list[(old_dep, new_dep)]
    rewrites: dict[Path, list[tuple[str, str]]] = {}

    while queue:
        target_mach_o, orig_source = queue.popleft()
        rpaths = get_rpaths(orig_source)
        deps = get_otool_deps(orig_source)
        file_rewrites: list[tuple[str, str]] = []

        for dep in deps:
            if is_system_lib(dep):
                continue

            resolved = resolve_dep_path(dep, orig_source, rpaths)
            if resolved not in copied:
                dest_name = resolved.name
                dest_path = frameworks_dir / dest_name
                shutil.copy2(resolved, dest_path)
                make_writable(dest_path)
                copied[resolved] = dest_path
                bundled_to_orig[dest_path] = resolved
                queue.append((dest_path, resolved))

            dest_name = copied[resolved].name
            new_dep = f"@rpath/{dest_name}"
            if dep != new_dep:
                file_rewrites.append((dep, new_dep))

        rewrites[target_mach_o] = file_rewrites

    print(f"Bundled {len(copied)} dylib(s) into {frameworks_dir}")

    # Rewrite install names and rpaths on all bundled dylibs
    for dest_path in sorted(copied.values()):
        make_writable(dest_path)
        run(["install_name_tool", "-id", f"@rpath/{dest_path.name}", str(dest_path)])

        for old_dep, new_dep in rewrites.get(dest_path, []):
            run(["install_name_tool", "-change", old_dep, new_dep, str(dest_path)])

        # Remove Homebrew / local rpaths from bundled dylibs and ensure @loader_path
        existing_rpaths = get_rpaths(dest_path)
        for rp in existing_rpaths:
            if rp.startswith("/opt/homebrew") or rp.startswith("/usr/local"):
                run(["install_name_tool", "-delete_rpath", rp, str(dest_path)], check=False)
        if "@loader_path" not in existing_rpaths:
            run(["install_name_tool", "-add_rpath", "@loader_path", str(dest_path)], check=False)

    # Rewrite main binary references and rpaths
    make_writable(main_bin)
    for old_dep, new_dep in rewrites.get(main_bin, []):
        run(["install_name_tool", "-change", old_dep, new_dep, str(main_bin)])

    main_rpaths = get_rpaths(main_bin)
    for rp in main_rpaths:
        if rp.startswith("/opt/homebrew") or rp.startswith("/usr/local"):
            run(["install_name_tool", "-delete_rpath", rp, str(main_bin)], check=False)
    if "@executable_path/../Frameworks" not in main_rpaths:
        run(
            ["install_name_tool", "-add_rpath", "@executable_path/../Frameworks", str(main_bin)],
            check=False,
        )

    # Ad-hoc sign every bundled dylib first (required on Apple Silicon after install_name_tool)
    for dest_path in sorted(copied.values()):
        run(["codesign", "--force", "--sign", "-", str(dest_path)])
    run(["codesign", "--force", "--sign", "-", str(main_bin)])

    # Strict verification gate
    all_targets = [main_bin] + sorted(copied.values())
    mpv_found = any("libmpv" in p.name for p in copied.values())
    if not mpv_found:
        raise RuntimeError("VERIFICATION FAILED: libmpv was not bundled into Contents/Frameworks!")

    for target in all_targets:
        for dep in get_otool_deps(target):
            if dep.startswith("/opt/homebrew") or dep.startswith("/usr/local"):
                raise RuntimeError(
                    f"VERIFICATION FAILED: {target.name} still references non-bundled path: {dep}"
                )
            if dep.startswith("@rpath/"):
                expected = frameworks_dir / dep[len("@rpath/"):]
                if not expected.exists():
                    raise RuntimeError(
                        f"VERIFICATION FAILED: {target.name} references missing bundled dylib: {dep}"
                    )

    print("VERIFICATION PASSED: All dependencies self-contained (zero /opt/homebrew refs).")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(f"Usage: {sys.argv[0]} <path/to/JellyRust.app>", file=sys.stderr)
        sys.exit(2)
    bundle_app(Path(sys.argv[1]).resolve())
