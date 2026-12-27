#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把整个 starguide/ 目录推到 GitHub（只用 HTTPS + GitHub API，**不需要装 git**）。

用法（在 starguide/ 这一层里运行）：

    GITHUB_TOKEN=ghp_xxxx python3 tools/push_github.py --repo starguide

    python3 tools/push_github.py --repo starguide --dry-run     # 只看会传哪些文件，不联网
    python3 tools/push_github.py --repo starguide --private     # 建私有仓库（默认公开）
    python3 tools/push_github.py --repo starguide --message "改了点东西"

token 需要的最小权限：
  · classic token（Settings → Developer settings → Personal access tokens → Tokens (classic)）：
      勾 `repo` **和** `workflow`（没有 workflow 会被 GitHub 拒绝：仓库里有 .github/workflows/ci.yml）
  · fine-grained token：
      Contents: Read and write、Workflows: Read and write；
      如果让脚本帮你建仓库，再加 Administration: Read and write
      （更省事的做法：先在网页上建好空仓库，这样只要 Contents + Workflows）

安全性：token 只在本机用、只发给 api.github.com；用完可以在 GitHub 页面点 Revoke 作废。
"""

import argparse
import base64
import json
import os
import sys
import urllib.error
import urllib.request

API = "https://api.github.com"
SKIP_DIRS = {".git", ".horizon", ".sunrise", "target", "__pycache__", ".idea", ".vscode", "node_modules"}
SKIP_FILES = {".DS_Store", "Thumbs.db"}


class ApiError(Exception):
    def __init__(self, code, method, path, text):
        super().__init__("[%s] %s %s\n%s" % (code, method, path, text[:600]))
        self.code = code


def http(method, path, token, body=None):
    data = None if body is None else json.dumps(body).encode("utf-8")
    req = urllib.request.Request(
        API + path,
        data=data,
        method=method,
        headers={
            "Authorization": "Bearer " + token,
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "starguide-push",
        },
    )
    try:
        last = None
        for attempt in range(4):
            try:
                with urllib.request.urlopen(req, timeout=90) as r:
                    raw = r.read()
                    return json.loads(raw) if raw.strip() else {}
            except urllib.error.HTTPError:
                raise
            except Exception as e:  # 网络抖动（RemoteDisconnected 之类）就重试
                last = e
                if attempt < 3:
                    import time
                    time.sleep(1.5 * (attempt + 1))
        raise SystemExit("连不上 api.github.com：%s\n（网络不稳，稍后再跑一次同一条命令即可）" % (last,))
    except urllib.error.HTTPError as e:
        raise ApiError(e.code, method, path, e.read().decode("utf-8", "replace"))
    except urllib.error.URLError as e:
        raise SystemExit("连不上 api.github.com：%s\n（检查网络，或稍后再跑一次）" % (e,))


def collect(root):
    out = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
        for name in sorted(filenames):
            if name in SKIP_FILES or name.endswith(".pyc"):
                continue
            full = os.path.join(dirpath, name)
            rel = os.path.relpath(full, root).replace(os.sep, "/")
            out.append((rel, full))
    return out


def main():
    ap = argparse.ArgumentParser(description="把本目录推到 GitHub（不需要 git）")
    ap.add_argument("--repo", required=True, help="仓库名，例如 starguide")
    ap.add_argument("--owner", default=None, help="仓库所有者，默认 = token 对应的账号")
    ap.add_argument("--branch", default=None, help="分支名，默认用仓库的默认分支（新仓库一般是 main）")
    ap.add_argument("--message", default="星引 Starguide：上传源码", help="commit 说明")
    ap.add_argument("--token", default=os.environ.get("GITHUB_TOKEN"), help="或用环境变量 GITHUB_TOKEN")
    ap.add_argument("--private", action="store_true", help="建私有仓库（Actions 会扣免费额度）")
    ap.add_argument("--dry-run", action="store_true", help="只列出要传的文件")
    ap.add_argument("--delete", default="", help="要删除的仓库路径，逗号分隔（例如 data/quests/core.json）")
    ap.add_argument("--root", default=".", help="要上传的目录，默认当前目录")
    args = ap.parse_args()

    root = os.path.abspath(args.root)
    if not (os.path.isfile(os.path.join(root, "sunrise-mod.toml")) or os.path.isfile(os.path.join(root, "horizon-mod.toml"))):
        raise SystemExit("在 %s 里没找到 sunrise-mod.toml —— 请先 cd 到 starguide/ 再跑这个脚本。" % root)

    files = collect(root)
    total = sum(os.path.getsize(f) for _, f in files)
    print("要上传的文件：%d 个，共 %.1f KB" % (len(files), total / 1024.0))
    if args.dry_run:
        for rel, full in files:
            print("  %-60s %7d" % (rel, os.path.getsize(full)))
        print("\n（--dry-run：没有联网，什么都没传）")
        return

    if not args.token:
        raise SystemExit(
            "缺少 token：\n"
            "  GITHUB_TOKEN=ghp_xxxx python3 tools/push_github.py --repo %s\n"
            "  或者加 --token ghp_xxxx" % args.repo
        )
    token = args.token.strip()

    me = http("GET", "/user", token)
    owner = args.owner or me["login"]
    print("GitHub 账号：%s" % me["login"])

    # 1) 仓库在不在？不在就建一个空的
    try:
        info = http("GET", "/repos/%s/%s" % (owner, args.repo), token)
        print("仓库已存在：%s/%s" % (owner, args.repo))
    except ApiError as e:
        if e.code != 404:
            raise
        if owner != me["login"]:
            raise SystemExit("仓库 %s/%s 不存在，而 --owner 不是你自己；请先在网页上把它建好。" % (owner, args.repo))
        body = {
            "name": args.repo,
            "description": "星引 Starguide —— Starling（Horizon）的原生模组：任务引导 + 进度推进",
            "private": bool(args.private),
            "auto_init": False,
            "has_issues": True,
        }
        info = http("POST", "/user/repos", token, body)
        print("已新建%s仓库：%s/%s" % ("私有" if args.private else "公开", owner, args.repo))

    base = "/repos/%s/%s" % (owner, args.repo)
    branch = args.branch or info.get("default_branch") or "main"

    # 2) 现有分支头（空仓库会 404）
    head = None
    base_tree = None
    try:
        ref = http("GET", base + "/git/ref/heads/" + branch, token)
        head = ref["object"]["sha"]
        commit = http("GET", base + "/git/commits/" + head, token)
        base_tree = commit["tree"]["sha"]
        print("已有分支 %s（在它上面追加提交）" % branch)
    except ApiError as e:
        if e.code not in (404, 409):
            raise
        # 空仓库：GitHub 的 Git Data API 这时候连 blob 都不让建（409 Git Repository is empty），
        # 所以先用 Contents API 建一个文件，把第一个提交造出来。
        first_rel, first_full = files[0]
        with open(first_full, "rb") as f:
            content = base64.b64encode(f.read()).decode("ascii")
        body = {"message": args.message, "content": content}
        try:
            http("PUT", base + "/contents/" + first_rel, token, dict(body, branch=branch))
        except ApiError as e2:
            if e2.code not in (404, 422):
                raise
            http("PUT", base + "/contents/" + first_rel, token, body)
        ref = http("GET", base + "/git/ref/heads/" + branch, token)
        head = ref["object"]["sha"]
        commit = http("GET", base + "/git/commits/" + head, token)
        base_tree = commit["tree"]["sha"]
        print("空仓库：已用第一个文件 %s 造出初始提交，分支 %s" % (first_rel, branch))

    # 3) 每个文件 → blob
    entries = []
    for i, (rel, full) in enumerate(files, 1):
        with open(full, "rb") as f:
            data = f.read()
        blob = http(
            "POST",
            base + "/git/blobs",
            token,
            {"content": base64.b64encode(data).decode("ascii"), "encoding": "base64"},
        )
        mode = "100755" if os.access(full, os.X_OK) and not rel.endswith((".json", ".toml", ".md", ".rs")) else "100644"
        entries.append({"path": rel, "mode": mode, "type": "blob", "sha": blob["sha"]})
        if i % 10 == 0 or i == len(files):
            print("  上传 %d/%d：%s" % (i, len(files), rel))

    # 4) 树 → 提交 → 分支
    for gone in [p.strip() for p in args.delete.split(",") if p.strip()]:
        entries.append({"path": gone, "mode": "100644", "type": "blob", "sha": None})
        print("  删除：%s" % gone)
    tree_body = {"tree": entries}
    if base_tree:
        tree_body["base_tree"] = base_tree
    tree = http("POST", base + "/git/trees", token, tree_body)

    commit_body = {"message": args.message, "tree": tree["sha"], "parents": [head]}
    new_commit = http("POST", base + "/git/commits", token, commit_body)
    http("PATCH", base + "/git/refs/heads/" + branch, token, {"sha": new_commit["sha"], "force": False})

    url = "https://github.com/%s/%s" % (owner, args.repo)
    print("")
    print("✅ 上传成功：%s" % url)
    print("   提交：%s" % new_commit["sha"][:12])
    print("   下一步：打开 %s/actions 看编译（第一次约 20–40 分钟）" % url)
    print("   跑完在页面最下面 Artifacts → starguide-build 下载 zip，里面的 starguide.hmod 就是要装的文件。")


if __name__ == "__main__":
    try:
        main()
    except ApiError as e:
        code = e.code
        hint = ""
        if code in (401, 403):
            hint = "\n提示：token 不对或权限不够。classic token 要同时勾 `repo` 和 `workflow`。"
        elif code == 404:
            hint = "\n提示：仓库/分支不存在，或 token 看不到它（私有仓库要 repo 权限）。"
        sys.exit("%s%s" % (e, hint))
