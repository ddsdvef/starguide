#!/usr/bin/env python3
"""Rust 源文件的静态自检（没有 rustc 的时候用）。

用法:
    python3 tools/lint_rs.py src

检查项：
1. 括号 / 方括号 / 花括号平衡（先剥掉注释、字符串、字符字面量）；
2. `mod X;` 都有对应的 `X.rs`；
3. 统计 `#[test]` 数量；
4. 统计 `CHECK(sdk)` 待核对点。
"""
from __future__ import annotations

import pathlib
import re
import sys


def strip_code(src: str) -> str:
    """把注释与字符串/字符字面量换成空格，只留下用于数括号的代码骨架。"""
    out: list[str] = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        nxt = src[i + 1] if i + 1 < n else ""
        if c == "/" and nxt == "/":
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif c == "/" and nxt == "*":
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append(" " * (j - i))
            i = j
        elif c == "r" and (nxt == '"' or nxt == "#"):
            m = re.match(r'r(#*)"', src[i:])
            if not m:
                out.append(c)
                i += 1
                continue
            hashes = m.group(1)
            end = src.find('"' + hashes, i + m.end())
            end = n if end < 0 else end + 1 + len(hashes)
            out.append(" " * (end - i))
            i = end
        elif c == '"':
            j = i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == '"':
                    j += 1
                    break
                j += 1
            out.append(" " * (j - i))
            i = j
        elif c == "'":
            # 字符字面量（跳过生命周期 'a）
            m = re.match(r"'(\\u\{[0-9a-fA-F]+\}|\\.|[^'\\])'", src[i:])
            if m:
                out.append(" " * m.end())
                i += m.end()
            else:
                out.append(c)
                i += 1
        else:
            out.append(c)
            i += 1
    return "".join(out)


PAIRS = {")": "(", "]": "[", "}": "{"}


def balance(src: str) -> str | None:
    stripped = strip_code(src)
    stack: list[tuple[str, int]] = []
    line = 1
    for ch in stripped:
        if ch == "\n":
            line += 1
        elif ch in "([{":
            stack.append((ch, line))
        elif ch in ")]}":
            if not stack or stack[-1][0] != PAIRS[ch]:
                return f"unbalanced '{ch}' at line {line}"
            stack.pop()
    if stack:
        ch, ln = stack[-1]
        return f"unclosed '{ch}' opened at line {ln}"
    return None


def main(argv: list[str]) -> int:
    root = pathlib.Path(argv[1] if len(argv) > 1 else "src")
    files = sorted(root.glob("*.rs"))
    bad = 0
    tests = 0
    checks = 0
    for f in files:
        src = f.read_text(encoding="utf-8")
        err = balance(src)
        if err:
            print(f"ERROR {f}: {err}")
            bad += 1
        tests += len(re.findall(r"#\[test\]", src))
        checks += len(re.findall(r"CHECK\(sdk\)", src))
    # mod 声明必须有对应文件
    lib = (root / "lib.rs").read_text(encoding="utf-8")
    for m in re.findall(r"^mod ([a-z_0-9]+);", lib, flags=re.M):
        if not (root / f"{m}.rs").exists():
            print(f"ERROR mod {m}; but {root}/{m}.rs is missing")
            bad += 1
    # 生成文件不手改
    for gen in ("pack_gen.rs", "tag_gen.rs"):
        p = root / gen
        if p.exists() and "@generated" not in p.read_text(encoding="utf-8")[:200]:
            print(f"WARN {p} has no @generated header")
    print(f"files={len(files)} tests={tests} check_sdk={checks} errors={bad}")
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
