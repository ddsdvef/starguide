# 星引 Starguide

Starling（Horizon 的 Android 移植：Rust 重写的 Minecraft: Java Edition 26.3）的原生模组：
任务引导 + 进度推进。设计文档在上一级的 `星引Starguide-设计方案.md`。

## 现在有什么（M1 收尾中）

| 路径 | 状态 |
| --- | --- |
| `data/starguide/quests/core.json` | ✅ 完整任务包：**7 章 / 35 任务 / 57 步 / 8 委托**，全中文文案 |
| `assets/starguide/lang/zh_cn.json` | ✅ 全部文本（420 个 key：章节/任务/步骤/三级提示/委托/星辉/UI/设置/反馈/物品名） |
| `data/starguide/horizon/item/*.json` | ✅ 4 个物品声明（星图仪 / 星屑 / 提示卷轴 / 跃迁卷轴） |
| `assets/starguide/items|models/item|textures/item/*` | ✅ 物品模型定义 + 4 张 16×16 占位贴图（`tools/gen_textures.py` 生成） |
| `data/starguide/recipe/*.json` | ✅ 3 个配方：星图仪 / 提示卷轴×2 / 跃迁卷轴（原版 `crafting_shapeless` 形式） |
| `data/starguide/tags/**` | ✅ 9 个标签（食物、铁甲、下界合金甲、敌对生物、远行群系、4 个图鉴起步样例） |
| `tools/validate_pack.py` | ✅ 校验器：`quests=35 steps=57 chapters=7 bounties=8 lang_keys=338 errors=0 warnings=0` |
| `tools/gen_pack_rs.py` → `src/pack_gen.rs` | ✅ JSON → Rust 静态表（零依赖、编译期定型）；委托已带 `dust_min/dust_max/xp` |
| `tools/gen_tag_rs.py` → `src/tag_gen.rs` | ✅ 标签 → Rust 静态表：`starguide:*` 的 9 个标签 **173 个成员**，纯字符串匹配即可判定 |
| `tools/gen_textures.py` | ✅ 纯 Python 出 16×16 PNG（不依赖 PIL） |
| `tools/lint_rs.py` | ✅ 无 rustc 时的静态自检：括号平衡 / `mod` 有文件 / 测试与 `CHECK(sdk)` 计数 |
| `src/quest.rs` | ✅ 数据模型 + 5 个单测 |
| `src/state.rs` | ✅ `PlayerState`（位集 + 活跃步骤 + 一次性标记 `flags`）+ 4 个单测 |
| `src/persist.rs` | ✅ 附件 ↔ blob 编解码（`Int` + `ByteArray`）+ 5 个单测 |
| `src/engine.rs` | ✅ `advance()` + 状态机 + 9 个单测（含「有进展就重置提示计时」「`Progress::merge` 去重」） |
| `src/reward.rs` | ✅ 奖励计划：星屑/星辉进状态，经验/物品/效果/解锁配方变原版命令 + 4 个单测（35 个任务逐个检查有奖励） |
| `src/inv.rs` | ✅ 背包差分（`have` 当前数 / `gained` 正增量、首帧不报获得）+ 5 个单测 |
| `src/bounty.rs` | ✅ 委托：槽位上限 3、按权重抽、目标/奖励在数据区间里压、心跳计时过期 + 8 个单测 |
| `src/chart.rs` | ✅ 星图屏的视图模型（节点状态 Locked/Active/Done、步骤行、进度指纹 `state_tag`）+ 6 个单测 |
| `src/focus.rs` | ✅ 「现在该看哪一步」的唯一答案（追踪 > 主线 > 支线 + 进度条 `bar()`）+ 6 个单测 |
| `src/hints.rs` | ✅ 三级提示节奏（60 s → 2 级、120 s → 3 级、3 天 → 💡、7 天拉满）+ 5 个单测 |
| `src/ui.rs` | ✅ 星图/HUD 纯布局与命中测试 + 5 个单测（竖屏/横屏/320 宽/120 窄屏、按钮 ≥44） |
| `src/lib.rs` | ✅ `Hooks` 接线：`pump()`（一次事件一次读写）→ 引擎 → 奖励 → 提示 → 表现；`STATE` + `LAST_INV` 两个附件；7 条服务端命令 + 客户端 `/xg`；15 个服务端钩子 + 8 个客户端钩子；`ChartPart` 让星图仪右键开屏；星图屏控件；HUD 真文字 + 进度条。**钩子签名/事件字段/host 方法名已按真实源码核对，`CHECK(sdk)` 0 处** |
| `docs-api-notes.md` | ✅ 从 `arismoko/horizon` **文档 + 源码 + 可编译示例**确认过的 API 速查表；最后一节是源码级核对结论（钩子签名规则、每个钩子的事件字段、7 个踩过的坑） |
| `Cargo.toml` / `horizon-mod.toml` | ✅ pin 已填真实值：`game 26.3` / `horizon c666da0c…` / `mixins 4b21053b…`（取自**上游** `horizon-rust/horizon` 的 26.3 SDK 快照 `sdk-c666da0c…`，2026-12-19） |
| `.github/workflows/ci.yml` | ✅ GitHub Actions 流水线：自检 → `cargo horizon-mod check` → `cargo test` → `cargo horizon-mod build`，产物 `starguide-build`（含 `starguide.hmod`） |
| `tools/push_github.py` + `教程-用GitHub编译和安装.md` | ✅ 不用 git 也能把整个目录推上 GitHub 的小脚本（`--dry-run` 可先看清单）；小白教程从注册账号写到装进游戏 |
| `.gitignore` | ✅ 忽略 `/.horizon` 与 `/target`（**根目录不能再放 `rust-toolchain.toml`**：包规则只允许 `horizon-mod.toml` 一个 toml，见 `docs-api-notes.md` M2.1） |

## 玩家能做什么（现在是这个形状）

| 入口 | 作用 |
| --- | --- |
| `K` 键 / `/xg` | 打开星图屏（章节 chips、星座节点、详情步骤、追踪/提示/关闭） |
| 星图仪（右键） | 同上；配方：纸 + 2 金粒 + 紫水晶碎片 |
| 提示卷轴（右键） | 当前活跃任务的一条「做法」级提示，扣 1 个；配方：纸 + 萤石粉 → 2 |
| 跃迁卷轴（右键） | 跳过一条支线（不发奖励），扣 1 个；配方：纸 + 末影珍珠 |
| `/starguide progress` | 任务数 / 星屑 / 点亮的宿 / 存活天数 + 「下一步 3/8 ███░░░」 |
| `/starguide hint` | 对每条活跃任务给一条「做法」级提示 |
| `/starguide track <quest>` / `untrack` | 追踪某个任务（HUD 与自动提示优先它） |
| `/starguide skip` | 跳过一条支线（主线 / 星核不行） |
| `/starguide bounty` | 列出 3 个委托槽（槽号 / 名字 / 进度 / 剩余分钟） |
| `/starguide bounty take` | 接一个委托（按权重抽，限时 20 分钟） |
| `/starguide bounty drop <slot>` | 放弃第 n 个委托 |

### 这一轮（M1.9）做完的 —— 按真实 SDK 源码对齐（"能跑、能加载"）

上一轮还有 31 处 `CHECK(sdk)`（名字靠猜）。这一轮直接把 `arismoko/horizon` 的**源码**拉下来逐个核对：

- 抓了 `hooks/*.rs`（side / contract / out）、`native_hooks/*.rs`（**参数名就是事件字段名**）、
  `mod-api-gen/src/{dispatch,host_param}.rs`（事件字段类型、`-> Flow` 规则、`HostSide`）、
  `host/*.rs`（host 方法名与返回类型）、`command/*.rs`（`CommandArgumentValue`），
  以及 3 个**能直接编译**的官方示例（`widget_screen.rs` / `greeter.rs` / `wasm-hello`）。
- 改掉的实质错误（都是编译不过或语义不对的）：
  1. `animal_tame` / `sleep_finished_time` / `item_fished` 必须**返回 `Flow`**（取消契约；fish 是 collect+cancel）；
  2. 事件里的玩家是 **`u128` uuid**，要 `host.player(uuid)`；`animal_tame` 的字段叫 **`tamer`**；
  3. `item_smelted.stack` 是 **`Option<&ItemStack>`**；`player_enchant_item` 的字段叫 **`item`**；
     `item_crafted` 还有 `recipe: &str`；
  4. `player_destroyed_block.state` / `entity_place.state` 是 **`BlockState`**（生成器把 `BlockStateId` 换掉了）
     ⇒ `state.block().id(host)`，`pick` / `place` 目标开始真的命中；
  5. `living_entity_use_item_finish` 是两侧钩子 ⇒ 收 **`HostSide`**，`HostSide::Server(h)` 才记进度；
  6. `DrawContext::text` 收 **`&str`**（不是 `Text`）⇒ HUD / 星图简介都先 `host.text_string(&Text)`；
     `text_width(&str) -> f32` 就在 `DrawContext` 上，`fill` / `fill_gradient` 返回 `()`；
  7. 客户端按钮要发的命令：`send_chat(&mut self, &str)` 是**可变**方法，而 `screen_mouse_*_pre` 只给
     `&dyn ClientHost` ⇒ 改成 `queue_cmd()` 排队、`client_tick_pre` 里发；
  8. `CommandArgumentValue` 的变体是 **`String(String)` / `Integer(i32)`**（不是 `Word` / `Int`）；
  9. `gui_render_post` 尊重 `event.gui_hidden`（F1）与 `host.playing()`。
- **4 个占位取值函数全部接上**（之前返回空 ⇒ 约 20 步目标不命中）：
  `block_id_of`（`state.block().id(host)`）、`position_of`（`player.entity().position(host)`）、
  `biome_of`（`player.level(host)` + `level.biome_at(host, pos)`）、
  `tag_match` 的原版分支（方块 `host.block_key` + `host.block_in_tag`；物品 `host.tags()` → `Tags::key` → `Tags::is_in_tag`）、
  `advancement_id_of`（直接用 `event.advancement`）。
- `horizon-mod.toml` 的 `[native]` 三个 pin 填成 2026-11-15 SDK 快照的真实值；
  `Cargo.toml` 去掉 wasm 才用的 `[package.metadata.horizon] sdk`。

### 这一轮（M1.8）做完的 —— HUD 真文字

拿到了 `arismoko/horizon` 的 `docs/modding/src/how-to/client/{hud-drawing,screen-clipping,styled-text-measurements}.md`，
把之前猜的 HUD 写法换成了文档里的：

- HUD 钩子是 **`gui_render_post`**，拿到的是 **`event.batch`**（`GuiBatch`）：
  `fill(rect, argb)` / `fill_gradient(rect, top, bottom)` / `text(&Text, [x, y], argb, shadow)`；
  不再是 `render_gui_post` + `event.draw`。
- 量文字宽度用 **`ClientHost::text_width(&Text) -> Result<i32, TextFormError>`**（GUI 像素），
  所以底板宽度是量出来的，不是拍脑袋的固定值。
- HUD 现在画的是：
  1. `★ 任务名`（翻译后的真文字）；
  2. `步骤文本 3/8`；
  3. 两条进度条（上：任务内必需步；下：当前步计数）；
  4. 没任务时一行灰字（`全部完成` / `暂无进行中的任务`），"紧凑模式"一行 `★ 章节 1/2`。
- 星图屏：画布顶部加了一行**章节简介**（`event.draw.text` + `push_clip` / `pop_clip` 裁剪）。

### 这一轮（M1.7）做完的

- **委托系统落地**（任务包里第 4 类内容，之前一直躺着）：
  - `src/bounty.rs`（纯逻辑）：`SLOTS = 3` 个槽，`roll()` 按 `weight` 在「已解锁且没接过」的池子里抽，
    `take()` 压目标计数（`count_min..=count_max`）与时限（`minutes × 1200` tick），
    `advance()` 用 `engine::advance_to()`（新加的带封顶版本）把触发喂给槽，全达标就清槽并返回下标，
    `expire()` 每秒减 20 tick，归零就过期；`reward()` 在 `dust_min..=dust_max` 里压星屑 + 固定经验。
  - 计时存「还剩多少 tick」而不是绝对时间：重开服 / 换存档不会漂。
  - `PlayerState` 新增 `bounties: Vec<bounty::Slot>`，`persist` 里每槽 22 字节（`index` + 2 组 `counts/targets` + `left`），
    坏 index 解码成空槽而不是崩。
  - `pump()` 里：每个触发同时喂给委托槽；完成 → 星屑进状态、经验变成 `/xp` 奖励命令；
    心跳（1 Hz）→ 计时前进 20 tick 并说过期。
  - 命令：`/starguide bounty`（列当前三个槽：槽号 / 委托名 / 进度 / 剩余分钟）、
    `bounty take`（接一个）、`bounty drop <slot>`（放弃）。
- 生成器把委托奖励也生成了（`dust_min/dust_max/xp`），所以委托不是白干。

### 这一轮（M1.6）做完的

- **星图屏变成真界面**：改用官方 `mod_api::client::widgets`（`Widgets` / `Button` / `Outcome`，
  写法照 `docs/modding/examples/src/widget_screen.rs`）：
  - 顶部 7 个章节按钮（章节名）、画布上每个星座节点一个小按钮（编号）、
    详情抽屉里「状态标记 + 节点号 + 任务名」标题行 + 每步一行 `▸ 砍 8 根原木 (3/8)`、
    底部三个动作按钮（追踪 / 提示 / 关闭）；**按钮自带文字，所以不用调没确认过的「绘制文字」API**；
  - 星座连线用 2×2 小方块画成点线（`ui::edge_dots`），节点画亮点；
  - 客户端每 tick 缓存一份同步过来的 `PlayerState`（`client_state`），进度一变就重建控件
    （指纹 = 章 / 选中 / `chart::state_tag` / 屏宽）。
- `ui.rs` 补三个纯几何函数（各带单测）：`detail_rows`（行不叠到按钮上）、`edge_dots`、`node_rect`（夹在画布内）。
- **4 个物品全部有用**：星图仪 → 开星图屏；提示卷轴 → `/starguide hint` 并扣 1 个；
  跃迁卷轴 → `/starguide skip` 并扣 1 个；星屑 = 任务奖励的货币。
- 新命令 `/starguide skip`：只能跳**支线**（追踪的优先），跳过后位集置上但不计 `quests_done`（`state::mark_done_quiet`），
  奖励不发放，随即 `pump` 一次让星核 / 后继任务结算。
- 3 个配方（`data/starguide/recipe/*.json`，原版 `crafting_shapeless`）。
- HUD 占位里多了一条**进度条**（上：焦点任务的三步进度；下：当前步计数），数据取客户端缓存的同步进度；
  文字仍等 GUI 层（`register_gui_layers` + `gui_layer_draw`）接上。

### 这一轮（M1.5）做完的

- `reward` / `inv` / `hints` 三个纯逻辑模块**接进了 `lib.rs`**：
  - 任务完成 → `reward::plan` → 星屑+星辉写状态，经验/物品/效果/配方走 `/xp` `/give` `/effect` `/recipe`；
  - 背包每 1 秒用 **`PlayerRef::inventory_slots(host)`**（文档明写的读法，非空槽 0..42）做差分，不用 `player_inventory_changed` 的事件字段；
  - 提示按 `hints::escalation` 升级：1 级只是 HUD 文本、2 级进 actionbar、3 级进聊天栏 + 提示音。
- 新增钩子：`animal_tame`、`player_enchant_item`、`brewing_complete`、`living_entity_use_item_finish`，`sleep_finished_time` 用 `sleep_timer >= 100` 判真正睡够。
- 命令：`/starguide progress | hint | track <quest> | untrack`；`progress` 会输出「下一步 + 计数 + 进度条」（和 HUD / 星图共用 `focus.rs` 的答案）。
- `ChartPart`：`starguide:chart` 右键开星图屏（官方 `#[horizon_part]` 写法）。
- 登录不再每次发星图仪（`PlayerState::flags` 第 0 位只发一次）。
- `server_tick` 只认 `ServerTickEnd`（钩子每 tick 触发两次，不筛会走双倍时钟），1 Hz 心跳做背包差分 + 群系/高度采样 + 每日计数。
- `use mod_api::*;`：上一版手工 `use` 漏了 13 个事件类型，现在整包导入。
- `tools/gen_tag_rs.py` + `src/tag_gen.rs`：`starguide:*` 标签静态查表，**57 步里有 5 步不再依赖 SDK 的标签 API**。

### 还差什么（M1 → M2）

- ✅ pin 已填（**上游** 26.3 SDK 快照 `sdk-c666da0c…`：`horizon c666da0c…` / `mixins 4b21053b…`；原先填的 `arismoko/horizon` fork 提交在拉 SDK 时会 404，已换掉）
- ✅ `CHECK(sdk)` 已清零（31 → 0）：钩子签名 / 事件字段 / host 方法名全部按源码改完
- ✅ 占位取值函数已接上：`block_id_of` / `position_of` / `biome_of` / `tag_match` 原版分支 / `advancement_id_of`
- ✅ **真实编译全绿**（2026-12-27，Actions run `52065269717`，commit `67006386`）：`cargo horizon-mod check`（host + wasm32）✅ → `cargo test` **72 passed / 0 failed** ✅ → `cargo horizon-mod build` 打出 `starguide.hmod`（49 个条目、111 556 字节）并用预编译 slices 编出 `libmod_starguide.so` ✅；有缓存后整轮约 1 分 30 秒
- ⬜ HUD 图标/细节样式（文字与进度条已上；`register_gui_layers` 自己建层还没用）
- ⬜ 命令子命令：`claim / mark / warp / reload`（`skip` / `bounty` 已做）
- ⬜ 服务端 TOML（`progress_mode` 等）+ 外部任务包覆盖（`horizon-mod-data/starguide/quests/*.json`）
- ⬜ 音效：现在用原版音（`minecraft:entity.player.levelup` 等）；自定义 `sounds.json` 留 M2

## 跑一下（不需要 Rust 也能跑的部分）

```sh
# 1) 校验任务包（含 lang key 完备性）
python3 tools/validate_pack.py data/starguide/quests/core.json assets/starguide/lang/zh_cn.json
# → quests=35 steps=57 chapters=7 bounties=8 lang_keys=338 errors=0 warnings=0

# 2) 打印任务包需要的全部 lang key
python3 tools/validate_pack.py data/starguide/quests/core.json --list-keys

# 3) 改完 core.json 后重新生成 Rust 静态表
python3 tools/gen_pack_rs.py data/starguide/quests/core.json src/pack_gen.rs

# 4) 改完标签后重新生成标签表
python3 tools/gen_tag_rs.py data/starguide/tags src/tag_gen.rs

# 5) 没有 rustc 时的静态自检
python3 tools/lint_rs.py src
# → files=14 tests=72 check_sdk=0 errors=0

# 6) 重新生成 4 张占位贴图
python3 tools/gen_textures.py
```

## 在 GitHub 上编译（本机不装 Rust）

> **第一次做？直接看 [`教程-用GitHub编译和安装.md`](教程-用GitHub编译和安装.md)** —— 从注册 GitHub、生成 token 到下载 `.hmod` 装进游戏，每一步都写了。
> 手机上没有 git 也没关系：`python3 tools/push_github.py --repo starguide` 一条命令就能把整个目录传上去（只用 HTTPS API）。

仓库里已经带好 `.github/workflows/ci.yml`：推到 GitHub 就自动跑，跑完在 Actions 的 Artifacts 里拿 `starguide.hmod`。

```sh
# 手机 / 没装 git：一条命令上传（token 需要 classic 的 `repo` + `workflow` 两个权限）
cd starguide
GITHUB_TOKEN=ghp_xxxx python3 tools/push_github.py --repo starguide
python3 tools/push_github.py --repo starguide --dry-run   # 先看看会传哪些文件（不联网）
```

### 一次性准备（把 `starguide/` 这一层作为仓库根推上去）

```sh
cd starguide            # Cargo.toml / horizon-mod.toml / .github 都在这一层
git init -b main
git add -A
git commit -m "星引 Starguide 0.1.0"
git remote add origin git@github.com:<你的账号>/starguide.git
git push -u origin main
```

> 私有仓库也能跑，但 Actions 分钟数计入免费额度（私有 2000 分钟/月）；冷启动一次约 20–40 分钟，主要花在
> `cargo install cargo-horizon-mod` 和两次 `cargo check` 上。第二次起有 `target` / `~/.cargo` 缓存会快很多。

### 流水线做什么

| 步骤 | 命令 | 意义 |
| --- | --- | --- |
| 自检 | `python3 tools/validate_pack.py …` + `lint_rs.py src` | 几秒：任务包、语言 key、Rust 静态检查 |
| 校验 | `cargo horizon-mod check --uses` | 拉 pin 住的 SDK；对 host 与 `wasm32-unknown-unknown` 各跑一次 `cargo check`；扫出 uses 表 |
| 单测 | `cargo test` | `src/*.rs` 里的 72 个 `#[test]`（纯逻辑，不需要游戏） |
| 打包 | `cargo horizon-mod build` | 出 `target/horizon-mod/starguide.hmod`，并用 SDK 的**预编译 slices** 把原生库真编一遍（`target/horizon-mod/native/<rev12>/`） |

`cargo horizon-mod build` 不需要游戏 jar：`dev::build_native` 用的是 release 里的预编译切片 + `rustc`，
所以 GitHub runner 上能完整跑完。真正装进游戏里那次编译由 launcher 做（见下一节第 4 条）。

### 拿产物

1. 仓库页 → **Actions** → 最新一次 `build`。
2. 页面底部 **Artifacts** → `starguide-build.zip`。
3. 解压得到 `starguide.hmod`（同时有 `check.log` / `test.log` / `build.log`，红了就看它）。

### 钉住的版本（四处必须一致）

| 位置 | 值 |
| --- | --- |
| `horizon-mod.toml` → `[native] horizon` | `c666da0ce8ba97d5542e9d321d40f9df10455e29` |
| `horizon-mod.toml` → `[native] mixins` | `4b21053b491513f3991272cca1898e39889de06c` |
| `.github/workflows/ci.yml` → `env.HORIZON_REV` | 同上（`cargo-horizon-mod` 本身也钉在这个 rev） |
| `ci.yml` → `RUST_TOOLCHAIN`（+ `rustup toolchain install`） | `1.99.1`（= SDK `sdk.json` 的 `toolchain.rust`） |

换构建时：`cargo horizon-mod update`（别手改三个 pin），再把 `HORIZON_REV` 跟着改，然后跑 `sdk diff` 看 API 变没变。

## 接上 SDK 之后（作者桌面，或本地已装 rustup）

> 先看 `docs-api-notes.md`：里面的钩子签名 / 事件字段都是按仓库源码核对过的（`CHECK` 已清零）。
> 第一次跑 `cargo horizon-mod check` 若报某个名字不对，按那张表改一行即可。

```sh
# 1) 拉 SDK（任意 cargo horizon-mod 命令都会拉 .horizon/sdk/，不入版本库、不进包）
cargo horizon-mod update

# 2) 单元测试（quest/state/persist/engine/reward/inv/hints/focus/chart/bounty/ui/tag_gen 都是纯 Rust，不依赖 SDK）
cargo test

# 3) 内容自检（物品声明 / 模型 / 标签）
cargo horizon-mod check

# 4) 编译进实例（需要允许原生代码）
horizon-launcher native-build . --instance "My Instance" --trust-native-code

# 5) 同一份源码的沙箱版（兜底分发）
cargo horizon-mod build --wasm
```

## 代码地图（读代码从这开始）

| 你想改… | 看这里 |
| --- | --- |
| 任务内容、数值、文案 | `data/starguide/quests/core.json` + `assets/starguide/lang/zh_cn.json`，改完跑生成器 |
| 某类目标的判定方式 | `src/engine.rs` 的 `advance()`（一个 `match` 管所有目标） |
| 「什么算完成、下一章怎么开」 | `src/engine.rs` 的 `apply_trigger()/settle()` |
| 委托怎么抽/计时/给多少 | `src/bounty.rs` + `data/starguide/quests/core.json` 的 `bounties` |
| 完成任务给什么 | `data/starguide/quests/core.json` 的 `rewards` → `src/reward.rs`（进状态 or 变命令） |
| 「持有 / 获得」怎么算 | `src/inv.rs` + `src/lib.rs` 的 `poll_inventory()` |
| 提示什么时候升级 | `src/hints.rs` + `src/lib.rs` 的 `tick_hint()` |
| 进度怎么存 | `src/state.rs`（结构）+ `src/persist.rs`（落盘形状）+ `src/lib.rs` 的 `STATE`（附件编解码） |
| 界面尺寸/按钮/命中 | `src/ui.rs`（有单测兜住手机尺寸） |
| 钩子接线/表现层 | `src/lib.rs`；签名/字段对照表在 `docs-api-notes.md` 最后一节 |
| 标签匹配 | `src/tag_gen.rs`（自己的一律静态），原版标签在 `src/lib.rs` 的 `tag_match()` |

## 数据约定（改数据前先看）

- 任务 id 一经发布**不可改名**（进度位集按下标存）；删任务留空位，不复用下标。
- 主线任务 ≤ 3 步；`kind: "chapter_star"` 的任务 `steps` 必须为空（`requires` 全完成即点亮）。
- 每个 step 要有 3 条提示（`starguide.hint.<quest>.<step>.0/1/2`）。
- 每章恰好一个 `chapter_star`，星座 `nodes` 数 ≥ 该章任务数，`star` 是它在星座里的节点下标。
- 跨章门：下一章第一条主线 `requires` 上一章的 `chapter_star`（校验器会给 WARN 提醒）。
- 每章同屏最多 1 条主线 + 2 条支线在跑（`engine::settle` 强制）；支线超过 2 条要等位置空出来。
- 标签文件里**不能出现 `#` 引用**（`tag_gen` 要把成员静态展开），校验器/生成器都会直接报错。
