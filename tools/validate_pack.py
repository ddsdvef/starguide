#!/usr/bin/env python3
"""星引 Starguide 任务包校验器

用法:
    python3 tools/validate_pack.py data/starguide/quests/core.json [assets/starguide/lang/zh_cn.json]
    python3 tools/validate_pack.py data/starguide/quests/core.json --list-keys      # 打印全部需要的 lang key

退出码 0 = 通过；1 = 有错误。
"""
from __future__ import annotations

import json
import re
import sys
from collections import defaultdict, deque

ID_RE = re.compile(r"^[a-z0-9_]{1,64}$")
RES_RE = re.compile(r"^(#)?[a-z0-9_.-]+:[a-z0-9_./-]+$")

BOONS = {"dawn", "hearth", "deeps", "wilds", "ember", "gate", "starfall"}
TIERS = {"main", "side"}
REWARD_TYPES = {"xp", "item", "currency", "effect", "boon"}
OBJECTIVE_TYPES = {
    "pick", "place", "craft", "smelt", "have", "obtain", "kill", "trade", "fish",
    "sleep", "eat", "tame", "enchant", "brew", "enter_dimension", "visit_biome",
    "reach_y", "distance_from_spawn", "advancement", "days_survived", "chapter_lit",
    "stat", "xp_level",
}
NEEDS_TARGET = {"pick": "block", "place": "block", "craft": "item", "smelt": "item",
                "have": "item", "obtain": "item", "kill": "entity", "eat": "item",
                "visit_biome": "biome"}


class Check:
    def __init__(self) -> None:
        self.errors: list[str] = []
        self.warnings: list[str] = []

    def err(self, where: str, msg: str) -> None:
        self.errors.append(f"{where}: {msg}")

    def warn(self, where: str, msg: str) -> None:
        self.warnings.append(f"{where}: {msg}")


def is_count(v, allow_range=False) -> bool:
    if isinstance(v, int) and not isinstance(v, bool) and v > 0:
        return True
    if allow_range and isinstance(v, list) and len(v) == 2 and all(
        isinstance(x, int) and not isinstance(x, bool) and x > 0 for x in v
    ):
        return v[0] <= v[1]
    return False


def check_objective(ck: Check, where: str, obj: dict, allow_range: bool) -> None:
    t = obj.get("type")
    if t not in OBJECTIVE_TYPES:
        ck.err(where, f"unknown objective type {t!r}")
        return
    field = NEEDS_TARGET.get(t)
    if field and field not in obj:
        ck.err(where, f"{t} needs {field!r}")
    for key in ("block", "item", "entity", "biome"):
        if key in obj and not RES_RE.match(str(obj[key])):
            ck.err(where, f"{key} is not a resource id/tag: {obj[key]!r}")
    if "count" in obj and not is_count(obj["count"], allow_range):
        ck.err(where, f"bad count {obj['count']!r}")
    if t in {"trade", "fish", "sleep", "tame", "enchant", "brew", "days_survived"} and "count" not in obj:
        ck.err(where, f"{t} needs count")
    if t == "reach_y" and not isinstance(obj.get("y"), int):
        ck.err(where, "reach_y needs int y")
    if t == "distance_from_spawn" and not (isinstance(obj.get("min"), int) and obj["min"] > 0):
        ck.err(where, "distance_from_spawn needs int min > 0")
    if t == "advancement" and not isinstance(obj.get("id"), str):
        ck.err(where, "advancement needs string id")
    if t == "enter_dimension" and not RES_RE.match(str(obj.get("dimension", ""))):
        ck.err(where, "enter_dimension needs dimension id")
    if t == "visit_biome" and obj.get("distinct") and not str(obj.get("biome", "")).startswith("#"):
        ck.warn(where, "distinct visit_biome needs a tag target to be meaningful")


def check_rewards(ck: Check, where: str, rewards: list, allow_range: bool) -> None:
    for i, r in enumerate(rewards or []):
        w = f"{where}.rewards[{i}]"
        t = r.get("type")
        if t not in REWARD_TYPES:
            ck.err(w, f"unknown reward type {t!r}")
            continue
        if t == "xp" and not is_count(r.get("amount")):
            ck.err(w, "xp reward needs amount")
        if t == "currency" and not is_count(r.get("count"), allow_range):
            ck.err(w, "currency reward needs count")
        if t == "item":
            if not RES_RE.match(str(r.get("item", ""))) or not is_count(r.get("count"), allow_range):
                ck.err(w, "item reward needs item + count")
        if t == "boon" and r.get("boon") not in BOONS:
            ck.err(w, f"unknown boon {r.get('boon')!r}")
        if t == "effect" and (not RES_RE.match(str(r.get("effect", ""))) or not is_count(r.get("seconds"))):
            ck.err(w, "effect reward needs effect + seconds")


def validate(pack: dict, lang: dict | None) -> Check:
    ck = Check()
    if pack.get("schema") != 1:
        ck.err("pack", f"schema must be 1, got {pack.get('schema')!r}")
    if not RES_RE.match(str(pack.get("id", ""))):
        ck.err("pack", "id must be namespace:path")

    chapters = pack.get("chapters") or []
    quests = pack.get("quests") or []
    bounties = pack.get("bounties") or []
    compendium = pack.get("compendium") or []
    if not chapters:
        ck.err("pack", "no chapters")
    if not quests:
        ck.err("pack", "no quests")

    chapter_ids: dict[str, dict] = {}
    for ch in chapters:
        cid = ch.get("id", "?")
        w = f"chapter {cid}"
        if not ID_RE.match(str(cid)):
            ck.err(w, "bad id")
        if cid in chapter_ids:
            ck.err(w, "duplicate chapter id")
        chapter_ids[cid] = ch
        if ch.get("boon") not in BOONS:
            ck.err(w, f"unknown boon {ch.get('boon')!r}")
        nodes = (ch.get("constellation") or {}).get("nodes") or []
        edges = (ch.get("constellation") or {}).get("edges") or []
        for a, b in edges:
            if not (0 <= a < len(nodes) and 0 <= b < len(nodes)):
                ck.err(w, f"constellation edge out of range: {(a, b)}")

    quest_ids: dict[str, dict] = {}
    by_chapter: dict[str, list[dict]] = defaultdict(list)
    for q in quests:
        qid = q.get("id", "?")
        w = f"quest {qid}"
        if not ID_RE.match(str(qid)):
            ck.err(w, "bad id")
        if qid in quest_ids:
            ck.err(w, "duplicate quest id")
        quest_ids[qid] = q
        if q.get("chapter") not in chapter_ids:
            ck.err(w, f"unknown chapter {q.get('chapter')!r}")
        else:
            by_chapter[q["chapter"]].append(q)
        if q.get("tier") not in TIERS:
            ck.err(w, f"tier must be main|side, got {q.get('tier')!r}")
        steps = q.get("steps") or []
        is_star = q.get("kind") == "chapter_star"
        if is_star:
            if steps:
                ck.err(w, "chapter_star quest must have no steps (it completes with its requires)")
        else:
            if not steps:
                ck.err(w, "non-star quest needs at least one step")
            if len(steps) > 3 and q.get("tier") == "main":
                ck.err(w, "main quest must have <= 3 steps")
        seen_steps = set()
        for s in steps:
            sid = s.get("id", "?")
            sw = f"{w} step {sid}"
            if not ID_RE.match(str(sid)):
                ck.err(sw, "bad step id")
            if sid in seen_steps:
                ck.err(sw, "duplicate step id in quest")
            seen_steps.add(sid)
            check_objective(ck, sw, s.get("objective") or {}, allow_range=False)
        check_rewards(ck, w, q.get("rewards") or [], allow_range=False)
        if q.get("choice"):
            check_rewards(ck, w + ".choice", q["choice"], allow_range=False)

    # requires + DAG
    graph: dict[str, list[str]] = {}
    for qid, q in quest_ids.items():
        reqs = q.get("requires") or []
        graph[qid] = [r for r in reqs if r in quest_ids]
        for r in reqs:
            if r not in quest_ids:
                ck.err(f"quest {qid}", f"unknown requires {r!r}")
    indeg = {k: 0 for k in graph}
    for qid, deps in graph.items():
        for d in deps:
            indeg[qid] += 1
    dq = deque([k for k, v in indeg.items() if v == 0])
    seen = 0
    while dq:
        n = dq.popleft()
        seen += 1
        for other, deps in graph.items():
            if n in deps:
                indeg[other] -= 1
                if indeg[other] == 0:
                    dq.append(other)
    if seen != len(graph):
        ck.err("quests", "requires graph has a cycle")

    # chapter rules
    for cid, ch in chapter_ids.items():
        qs = by_chapter.get(cid, [])
        stars = [q for q in qs if q.get("kind") == "chapter_star"]
        if len(stars) != 1:
            ck.err(f"chapter {cid}", f"needs exactly one chapter_star quest, found {len(stars)}")
        nodes = (ch.get("constellation") or {}).get("nodes") or []
        if nodes and len(qs) > len(nodes):
            ck.err(f"chapter {cid}", f"{len(qs)} quests but only {len(nodes)} constellation nodes")
        stars_idx = [q.get("star") for q in qs]
        for q in qs:
            st = q.get("star")
            if not isinstance(st, int) or (nodes and not 0 <= st < len(nodes)):
                ck.err(f"quest {q.get('id')}", f"star index {st!r} out of range")
        if len(set(stars_idx)) != len(stars_idx):
            ck.err(f"chapter {cid}", "two quests share a star index")

    # chapter gate: first main quest of a later chapter must require the previous chapter_star
    order = sorted(chapter_ids, key=lambda c: chapter_ids[c].get("order", 99))
    for i, cid in enumerate(order):
        qs = by_chapter.get(cid, [])
        mains = sorted([q for q in qs if q.get("tier") == "main" and q.get("kind") != "chapter_star"],
                       key=lambda q: q.get("star", 99))
        if not mains:
            ck.err(f"chapter {cid}", "no main quest")
            continue
        if i > 0:
            prev = order[i - 1]
            prev_star = [q["id"] for q in by_chapter.get(prev, []) if q.get("kind") == "chapter_star"]
            if prev_star and prev_star[0] not in (mains[0].get("requires") or []):
                ck.warn(f"chapter {cid}", f"first main quest does not require {prev_star[0]} (chapter gate)")

    # bounties
    for b in bounties:
        bw = f"bounty {b.get('id', '?')}"
        if not ID_RE.match(str(b.get("id", ""))):
            ck.err(bw, "bad id")
        if not is_count(b.get("time_minutes")):
            ck.err(bw, "needs time_minutes")
        if not is_count(b.get("weight")):
            ck.err(bw, "needs weight")
        objs = b.get("objectives") or []
        if not objs:
            ck.err(bw, "no objectives")
        for o in objs:
            check_objective(ck, bw, o, allow_range=True)
        check_rewards(ck, bw, b.get("rewards") or [], allow_range=True)
        # 生成器只把 currency / xp 写进 BountyDef，其他类型会被默默丢掉 → 直接报错
        kinds = [r.get("type") for r in (b.get("rewards") or [])]
        extra = [k for k in kinds if k not in ("currency", "xp")]
        if extra:
            ck.err(bw, f"bounty rewards only support currency/xp, got {extra}")
        if kinds.count("currency") != 1:
            ck.err(bw, "bounty needs exactly one currency reward")
        rc = b.get("requires_chapter")
        if not is_count(rc) or not (1 <= rc <= 7):
            ck.err(bw, f"requires_chapter must be 1..=7, got {rc!r}")
        if len(objs) > 2:
            ck.err(bw, "at most 2 objectives per bounty (bounty::MAX_OBJ)")

    for c in compendium:
        cw = f"compendium {c.get('id', '?')}"
        for k in ("id", "kind", "target", "total", "title", "milestones"):
            if k not in c:
                ck.err(cw, f"missing {k}")
        if c.get("kind") not in {"entity_type", "block", "biome", "item"}:
            ck.err(cw, f"bad kind {c.get('kind')!r}")

    # lang keys
    keys = required_lang_keys(pack)
    if lang is not None:
        missing = [k for k in keys if k not in lang]
        for k in missing:
            ck.err("lang", f"missing key {k}")
    return ck


def required_lang_keys(pack: dict) -> list[str]:
    keys: list[str] = []
    for ch in pack.get("chapters") or []:
        keys += [ch["name"], ch["blurb"]]
    for q in pack.get("quests") or []:
        keys += [q["title"], q["summary"]]
        for s in q.get("steps") or []:
            keys.append(f"starguide.step.{q['id']}.{s['id']}")
            for i in range(3):
                keys.append(f"starguide.hint.{q['id']}.{s['id']}.{i}")
    for b in pack.get("bounties") or []:
        keys.append(b["title"])
    for c in pack.get("compendium") or []:
        keys.append(c["title"])
    for boon in sorted(BOONS):
        keys += [f"starguide.boon.{boon}", f"starguide.boon.{boon}.desc"]
    return keys


def main() -> int:
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if not args:
        print(__doc__)
        return 2
    with open(args[0], encoding="utf-8") as f:
        pack = json.load(f)
    if "--list-keys" in sys.argv:
        for k in required_lang_keys(pack):
            print(k)
        return 0
    lang = None
    if len(args) > 1:
        with open(args[1], encoding="utf-8") as f:
            lang = json.load(f)
    ck = validate(pack, lang)
    for w in ck.warnings:
        print("WARN ", w)
    for e in ck.errors:
        print("ERROR", e)
    n_q = len(pack.get("quests") or [])
    n_s = sum(len(q.get("steps") or []) for q in pack.get("quests") or [])
    print(f"quests={n_q} steps={n_s} chapters={len(pack.get('chapters') or [])} "
          f"bounties={len(pack.get('bounties') or [])} "
          f"lang_keys={len(required_lang_keys(pack))} errors={len(ck.errors)} warnings={len(ck.warnings)}")
    return 1 if ck.errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
