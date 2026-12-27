# 接线笔记：文档里确认过的 API（Starguide 用到的）

来源是 `arismoko/horizon` 的 `docs/modding/src/**`（230 篇）**+ 仓库源码 + 3 个可编译示例**；
每条后面标了出处。M1.9 已按源码把 `src/lib.rs` 里 31 处 `CHECK(sdk)` 全部改完（结论在最后一节）。

## 模组外壳

| 事情 | 文档里的写法 | 出处 |
| --- | --- | --- |
| 入口 | crate 根唯一 `#[mod_api::horizon_mod] impl Hooks for Mod`；`Mod: Default` | `start/writing-hooks.md` |
| 监听顺序 | `#[listener(priority = i32, receive_cancelled)]` | 同上 |
| 两侧都跑 | `host: HostSide<'_>`，`HostSide::Server(h)` / `HostSide::Client(h)` | `examples/wasm-hello` |
| 服务端 tick | `fn server_tick(&self, host: &mut dyn ServerHost, e: &mut ServerTickEvent<'_>)`，**每 tick 触发两次**，判 `matches!(e.phase, mod_api::ServerTickPhase::ServerTickEnd { .. })` | `examples/wasm-hello/src/lib.rs` |
| 离线查钩子 | `cargo horizon-mod hooks <text>`（读 `surface.json`，不联网） | `reference/sdk/02-surface.md` |

## 附件（存档）

| 事情 | 写法 | 出处 |
| --- | --- | --- |
| 定义 | `static X: AttachmentType<T> = AttachmentType { namespace, name, default: \|\| .., codec: Some(AttachmentCodec { encode, decode }), copy_on_death, sync };` | `concepts/attachments.md` |
| 读写 | `X.get(&mut *host, Holder::Player(uuid))`, `.set(host, holder, v)`, `.has`, `.get_existing`, `.remove` | 同上 |
| `Holder` | `Holder::Player(uuid)` / `Holder::Level` / `Holder::Chunk([x,z])` / `Holder::BlockEntity([x,y,z])` / `Holder::Entity(id)` | 同上 |
| 限制 | `sync: true` 与 `copy_on_death: true` **都必须有 codec**；`copy_on_death` 无 codec 会报 `InvalidCopyPolicy` | 同上 |
| 客户端读 | `Host::attachments()` 返回服务器同步的副本，`get` 解码它 | 同上 |
| 客户端克隆 | `player_clone` 的 `event.original: OriginalPlayerRef`（`attachment` / `position` / `dimension` / `level` / `inventory_slot`），`event.player` 是**新玩家的 uuid** | 同上 |

## 服务端服务 / 玩家 / 命令

| 事情 | 写法 | 出处 |
| --- | --- | --- |
| 控制台命令 | `host.commands().run_command(line)`（权限 4，去前导 `/`）；`.feedback(text)`；`.refresh_commands()` | `how-to/entities/server-commands.md` |
| 以玩家身份 | `player.entity().run_command_with_output(host, line, PermissionLevel::Gamemasters)` → `CommandResult { success, feedback }`；`run_command(host, line, level) -> bool` | `server-services-and-players.md` |
| 权限 | `PermissionLevel::Gamemasters`；`PermissionLevel::from_level(i32::from(player.permission_level(host)?))` | `server-commands.md` |
| 广播 | `host.messages().broadcast(text)`；`text_allowed(text)` | `server-services-and-players.md` |
| 找人 | `host.players().server_players()` / `.acting_player()` / `.player_by_name(name)` | 同上 |
| 找世界 | `host.levels().list_levels()` | 同上 |
| 玩家读 | `player.uuid()`, `.name(host)`, `.permission_level(host)`, `.address(host)`, `.level(host)`, `.dimension(host)` | 同上 |
| 玩家说 | `player.tell(host, text)`, `.action_bar(host, text)`, `.tab_list(host, h, f)` | 同上 |
| 睡觉 | `player.sleep_timer(host)`（0..109，**100 = 睡够**）, `.counts_for_sleep(host)`, `.sleep_ignored(host)` | 同上 |
| 背包（只读） | `player.inventory_slots(host)` → 非空槽，槽号 0–35 主背包、36–39 脚到头、40 副手、41 body、42 saddle | 同上 |
| 背包（写） | `player.set_inventory_slot(host, slot, stack)`, `.give_stack(host, stack)`, `.ender_chest(host)`, `.persistent_data(host)` | 同上 |
| 命令注册 | `event.commands.push(Command::new("ns cmd <x:word> <n:int> <target:players>"))` | `server-commands.md` |
| 命令事件 | `event.command.literals` / `.argument(name)`；`event.source: CommandSource`（`Player { player, .. }` / `Console { .. }` / …）；`Flow::Cancel` 表示已处理 | 同上 |
| 参数种类 | `word` / `greedy` / `int` / `bool` / `player` / `players` / `entity` / `entities` / `resource:<registry>` / `vec3` / `column_pos` / `rotation` / `dimension` / `nbt` / `mod_id` | 同上 |
| 参数值 | `CommandArgumentValue::{Player, Players, Entity, Entities, Vec3([f64;3]), ColumnPos([i32;2]), Rotation([f32;2]), Dimension(LevelRef), Nbt(Compound), Id, Custom { kind, value }}` | 同上 |
| 固定词表 | `r.register_command_argument("mode", ChoiceArgument::new(["low", "high"]))` | 同上 |

## 画东西（HUD / 屏幕）

| 事情 | 写法 | 出处 |
| --- | --- | --- |
| HUD 钩子 | `fn gui_render_post(&self, host: &dyn ClientHost, e: &mut GuiRenderPostEvent<'_>)`，画到 **`e.batch`**（`GuiBatch`） | `how-to/client/hud-drawing.md` |
| 屏幕钩子 | `fn screen_render_post(&self, host: &dyn ClientHost, e: &mut ScreenRenderPostEvent<'_>)`，画到 **`e.draw`**（`DrawContext`） | `examples/widget_screen.rs` |
| 共同调用 | `fill([x,y,w,h], 0xAARRGGBB)`、`fill_gradient(rect, top, bottom)`、`text(&Text, [x,y], argb, shadow)`、`sprite`、`item_stack` | `hud-drawing.md` |
| 裁剪 | `push_clip([x,y,w,h]) -> Result<(), GuiClipRefusal>`、`pop_clip()`（最多 64 层） | `screen-clipping.md` |
| 量文字 | `ClientHost::text_width(&Text) -> Result<i32, TextFormError>`；`text_split(&Text, i32) -> Result<Vec<Text>, _>`；`text_string(&Text)`；`text_visual_order(&Text)` | `styled-text-measurements.md` |
| 模组屏幕 | `host.mod_screen()` / `host.mod_screen_open(ID)` / `host.mod_screen_close(ID)`；`host.playing()` | `examples/widget_screen.rs` |
| 控件 | `mod_api::client::widgets::{Widgets, Button, TextField, WidgetId, Outcome}`：`Widgets::new()`, `add_button(Button::new([x,y,w,h], Text))`, `draw(&mut *e.draw, host, mouse)`, `mouse_pressed(host, at, button, modifiers)`, `mouse_released(button)`, `mouse_dragged(host, at, button)`, `key_pressed`, `char_typed`, `Outcome::{Pressed(id), handled()}` | 同上 |
| 屏幕输入钩子 | `screen_mouse_button_pressed_pre` / `_released_pre` / `screen_mouse_dragged_pre` / `screen_key_pressed_pre` / `screen_char_typed_pre`，事件里有 `event.screen.mouse`, `event.button`, `event.modifiers` | 同上 |
| 提示音 / 吐司 | `toast_add`（`ToastAddEvent { kind: ToastKind, title, description }`，`Flow::Cancel` 丢弃） | `toast-notifications.md` |

## 物品 / 内容 / 标签

| 事情 | 写法 | 出处 |
| --- | --- | --- |
| 物品行为 | `#[mod_api::horizon_part] impl ItemPart for P { fn use_item(&self, host: HostSide<'_>, e: &mut UseItemEvent<'_>) -> Option<InteractionResult> }` | `examples/wasm-hello` |
| 挂上去 | `let k = r.item_key("ns:id"); r.item_part(k, P);` | 同上 |
| 物品堆 | `stack.item().id(host)`、`stack.count()`、`host.item_from_snbt(snbt)` | `wasm-hello`、`server-services-and-players.md` |
| 键 / id | `r.block_key(id)`、`host.block_key(id) -> Option<BlockKey>`、`key.id(host)` | `registry-keys.md` |
| 方块状态 | `host.block_state_default(key)`、`LevelHost::block_state(pos)`、`block_state_id(name)` | 同上 |
| 标签 | `LevelHost::block_in_tag(block_key, tag)`；物品 `host.tags()` → `Tags::key` → `Tags::is_in_tag` / `.items` / `.fluids` | `hooks-and-the-host.md` |
| 自建物品 | `data/<id>/horizon/item/<name>.json`：`template` + `max_stack_size` / `rarity` / `components` | `content-mods.md` |
| 配方 | `data/<ns>/recipe/<name>.json`，`type` 是**序列化器 id**；原版合成序列化器产 `minecraft:crafting`；模组配方不进配方书，`/recipe give` 能记 | `crafting-recipe-kinds.md` |
| 标签合并 | 各模组同名标签按加载顺序追加；`"replace": true` 先清空 | `content-mods.md` |
| 其它数据 | 附魔 `data/<ns>/enchantment/`，群系修改 `data/<ns>/neoforge/biome_modifier/`，结构追加 `horizon:add_to` | 同上 |
| JSON 解析 | `mod_api::serde_json`（`json!` 可用） | `examples/wasm-hello` |

## 源码核对过的（M1.9）：31 处 CHECK 全部清零

来源不是文档，是 `arismoko/horizon` 的**源码与可编译示例**：

- `crates/horizon-mod-vocab/src/hooks/<hook>.rs` —— 每个钩子的 `side` / `contract` / `out`
- `crates/horizon-client/src/game/native_hooks/<hook>.rs` —— `native_<hook>(...)` 的参数名
  （生成器把参数名直接做成事件字段名）
- `crates/horizon-mod-api-gen/src/dispatch.rs` —— 事件字段类型、取消契约的返回类型
- `crates/horizon-mod-api-gen/src/host_param.rs` —— 钩子方法的 host 参数类型
- `docs/modding/examples/src/{widget_screen,greeter}.rs`、`examples/wasm-hello/src/lib.rs`
- `crates/horizon-mod-vocab/src/host/*.rs`（players / draw / client_text / entities / levels / tags /
  keys / block_states / services / client_input / network / config / advancements）
- `crates/horizon-mod-vocab/src/command/{mod,types}.rs`

### 钩子签名规则

| 事情 | 结论 |
| --- | --- |
| 监听型（`contract = listen`） | 返回 `()` |
| 取消型（`contract = cancel`，`out` 是 `&mut bool`） | **返回 `Flow`**（`Flow::Cancel` 置位） |
| 收集型（`contract = collect`） | 返回 `()`，结果写进事件里的 `Vec`（`event.commands` / `event.drops`） |
| 收集 + 可取消（`item_fished`） | **也返回 `Flow`**（`dispatch.rs` 的 `collect_cancel` 分支） |
| 客户端钩子 | 原生 `native_x(&self, ..)` ⇒ `host: &dyn ClientHost`；`&mut self` ⇒ `host: &mut dyn ClientHost` |
| 两侧钩子（`side = "both"`） | `host: HostSide<'_>`；`HostSide::Server(h)` / `HostSide::Client(h)` 里都是 `&mut dyn …Host` |
| 事件里的玩家 | `player: u128`（uuid）——用 `host.player(uuid)` 换 `PlayerRef`；`animal_tame` 的字段名叫 **`tamer`** |

### 我们这 15+ 个钩子的事件字段（照 native 参数名）

| 钩子 | 事件字段（本模组用到的） |
| --- | --- |
| `player_logged_in` / `player_logged_out` | `player: u128`, `name: &str` |
| `server_tick` | `phase`（`ServerTickPhase::ServerTickEnd { .. }`） |
| `player_destroyed_block` | `pos: [i32;3]`, `state: BlockState`, `block_entity: Option<Compound>`（**没有玩家字段**） |
| `entity_place` | `placer: Option<EntityRef>`, `pos`, `state: BlockState`, `placed_against`, `placement` |
| `item_crafted` | `player: u128`, `recipe: &str`, `stack: &ItemStack`, `inputs: &[Option<ItemStack>]` |
| `item_smelted` | `player: u128`, `stack: Option<&ItemStack>`, `amount_removed: u32` |
| `mob_killed` | `player: u128`, `entity: u32`, `kind: &str` |
| `player_trade` | `player: u128`, `name: &str`, `entity_id: u32` |
| `item_fished` | `player: u128`, `drops`, `rod_damage`, `cancel`（返回 `Flow`） |
| `sleep_finished_time` | `dimension: &str`, `current: i64`, `new_time: i64`, `adjustment`, `canceled`（返回 `Flow`；**没有玩家**） |
| `player_changed_dimension` | `player: u128`, `name`, `from: &str`, `to: &str` |
| `player_advancement_done` | `player: u128`, `name`, `advancement: &str`（就是进度 id） |
| `animal_tame` | `tamer: u128`, `tamer_entity_id: i32`, `entity: u32`, `kind: &str`, `cancel`（返回 `Flow`） |
| `player_enchant_item` | `player: u128`, `player_entity_id: i32`, `item: &ItemStack`, `enchantments` |
| `brewing_complete` | `pos: [i32;3]`（**没有玩家**） |
| `living_entity_use_item_finish` | `stack: &ItemStack`, `entity: Option<i32>`, `hand`, `duration`, `result`（`HostSide`） |
| `register_commands` / `register_client_commands` | `commands: Vec<Command>` |
| `run_mod_command` | `source: CommandSource`, `command: CommandInvocation` |
| `command`（客户端） | `command: &str`, `ran: bool` |
| `input_key` | `key: &str`, `layout_key: Option<&str>`, `raw_code: u32`, `action: KeyAction`, `modifiers: u32` |
| `gui_render_post` | `batch`（`DrawContext`）, `gui_hidden: bool`, `focused: bool` |
| `screen_render_post` | `draw`（`DrawContext`）, `screen: &ScreenView<'_>`（`.mouse`） |
| `screen_mouse_button_pressed_pre` | `screen`, `button: i32`, `modifiers: u32`, `canceled`（返回 `Flow`） |
| `screen_mouse_button_released_pre` | `screen`, `button`, `modifiers`（返回 `Flow`） |
| `screen_mouse_dragged_pre` | `screen`, `button`, `delta: [f32;2]`, `modifiers`（返回 `Flow`） |

### 类型 / 方法的坑（都改过了）

| 之前写的 | 源码里是 |
| --- | --- |
| `event.state: BlockStateId` 直接取 id | 生成器把 `BlockStateId` 换成拥有的 **`BlockState`**（`dispatch.rs`），于是 `state.block()` → `BlockKey` → `block.id(host)` |
| `CommandArgumentValue::Word/Text/Int` | **`String(String)` / `Integer(i32)`**（`command/mod.rs`） |
| `DrawContext::text(&Text, ..)` | **`text(&str, [x,y], argb, shadow)`**；组件先 `ClientHost::text_string(&Text)` 解析。`fill`/`fill_gradient`/`text` 都回 `()`，`text_width(&str) -> f32` 就在 `DrawContext` 上 |
| 客户端钩子里直接 `host.send_chat(..)` | `send_chat(&mut self, &str)` 是**可变**方法（`host/network.rs`），而 `screen_mouse_*_pre` 只给 `&dyn ClientHost` ⇒ 按钮动作排队，`client_tick_pre` 里发 |
| `player.position(host)` | `player.entity().position(host)`（`entity_position` 在 `host/entities.rs`）；群系 `player.level(host)?` + `level.biome_at(host, [x,y,z])` |
| `LevelRef::is_in_tag` | 方块 `host.block_key(id)?` + `host.block_in_tag(block, tag) -> Option<bool>`；物品 `host.item_key(&Identifier)?` + `host.tags()`（`Tags::key` → `Tags::is_in_tag`） |
| `Tag::ByteArray` 待确认 | 确认：`Tag::ByteArray(Vec<u8>)`（`crates/horizon-core/src/nbt.rs`） |
| `HostSide::Client(host)` 类型 | `&mut dyn ClientHost`（`backend.rs` 的 `reborrow` 是 `&mut **host`） |
| 客户端读附件 | `sync: true` 的附件在客户端有副本，`AttachmentType::get(host, holder)` 直接解码（`attachments.md`） |

---

## M2.0：换到上游 26.3 SDK + GitHub Actions 编译

### 为什么换 pin（三处必须一致）

原先的 `[native]` 三个 pin 来自 **`arismoko/horizon`（fork，pushed 2026-12-11）**。
但 `cargo horizon-mod` 拉 SDK 是去**上游** `horizon-rust/horizon` 的 releases 找 `sdk-<commit>` 的
（`cargo-horizon-mod/src/sdk_fetch.rs` 的 `ensure_sdk`：只认签名发布列表里有的 build），
fork 的 `db7638b3…` 在上游没有对应 release ⇒ **第一次跑就会 404**。

| 位置 | 现在填的 |
| --- | --- |
| `horizon-mod.toml` `[native] game` | `26.3` |
| `horizon-mod.toml` `[native] horizon` | `c666da0ce8ba97d5542e9d321d40f9df10455e29`（2026-12-19） |
| `horizon-mod.toml` `[native] mixins` | `4b21053b491513f3991272cca1898e39889de06c` |
| `.github/workflows/ci.yml` `env.HORIZON_REV` | 同上（`cargo install --git … --rev` 也钉它） |
| `rust-toolchain.toml` / `ci.yml` `RUST_TOOLCHAIN` | `1.99.1`（= `sdk.json` 的 `toolchain.rust`） |

来源：上游 release `sdk-c666da0ce8ba97d5542e9d321d40f9df10455e29` 的 `sdk.json`
（`build.commit` / `mixins.rev` / `toolchain.rust`；`package_format 6`、`content_api 0.2`）。

### CI 会真的跑哪三件事

`cargo horizon-mod check`（`cargo-horizon-mod/src/sdk_cmds.rs` 的 `check_mod`）做的事：

1. 读包、查资源引用（`content::references::check`）；
2. `ensure_sdk` → 把 SDK 解到 `.horizon/sdk/`；
3. **对 host 和 `wasm32-unknown-unknown` 各跑一次 `cargo check`**；
4. 扫 uses 表（`uses_table::scan_for_sdk`），打包时写进 `uses.json`。

`cargo horizon-mod build`（`main.rs` 的 `build_command`）在 native 项目上还会调
`dev::build_native`：用 release 里的**预编译 slices**（runtime / api / engine）+ `rustc 1.99.1`
把原生库真编一遍，**不需要游戏 jar** ⇒ GitHub runner 完全跑得完。
（`dev::build_native` 要求 rustc 恰好是 `slices.rustc_version`；不一致会提示
`rustup toolchain install <ver>`，`rust-toolchain.toml` 已经把 1.99.1 钉住。）

### 这一轮抓到的**真编译错误**（静态 lint 看不出来的那种）

`impl Hooks for Starguide { … }` 里曾经塞了两个**不属于 trait 的辅助方法**
（`queue_cmd` / `chart_input`，第 1024/1031 行）。
Rust 的 trait impl **不允许**定义 trait 之外的方法（`method … is not a member of trait Hooks`）。
已把它们挪回 `impl Starguide { … }`（`src/lib.rs` 第 546/553 行）。
⇒ 这类问题只有真编译能抓；所以 CI 是必须跑的，不是锦上添花。

### 按上游 26.3 源码（c666da0c）复核过的点

| 我们用的 | 26.3 里（文件） | 结论 |
| --- | --- | --- |
| 29 个钩子名 | `crates/horizon-mod-vocab/src/hooks/*.rs` 全部存在 | ✅ 没改名/没删 |
| side / contract / out | 同上 30 个文件逐个对过 | ✅ 与 M1.9 一致；`register_client_commands` 与 `command` 升到 **version 2**（只影响 wasm 线布局，不改 Rust 签名） |
| 返回 `Flow` 的三个（`animal_tame` / `sleep_finished_time` / `item_fished`） | `dispatch.rs`：`collect + cancellable + cancel: &mut bool` → `-> Flow`；`Cancel + &mut bool` → `-> Flow` | ✅ |
| `living_entity_use_item_finish` 收 `HostSide` | `host_param.rs`：`Side::Both` → `HostSide` | ✅ |
| 客户端钩子的 host | `mutable` ⇒ `&mut dyn ClientHost`；否则 `&dyn ClientHost`（`host_param.rs`） | ✅ 与 `screen_render_post`/`gui_render_post` 只读一致 |
| `CommandSource::Player { player, permission }` | `command/mod.rs` | ✅ 字段名没变 |
| `CommandArgumentValue::{String, Integer}` | 同上（还多了 `Long(i64)`/`Number`/`Boolean`/`Player`/`Entity`/`Vec2`/`ResourceOrTag`，`#[non_exhaustive]`） | ✅ |
| `level.respawn_data(host)` | `host/levels.rs` 的 `fn level_respawn_data(&self, level: LevelRef) -> Option<RespawnData>` | ✅ |
| `level.biome_at(host, pos)` | `host/levels.rs` 的 `fn level_biome_at(…, pos: [i32;3]) -> Option<String>` | ✅ |
| `player.sleep_timer(host)` | `host/players.rs` 的 `fn player_sleep_timer(&self, player: PlayerRef) -> Option<u32>` | ✅ |
| `tags.is_in_tag(item, tag)` | `world/tags.rs` 的 `fn is_in_tag(&self, _item: ItemKey, _tag: TagKey) -> Option<bool>` | ✅ |
| `mod_screen_open / close / mod_screen` | `host/screens.rs`：`(&mut self, mod_id: &str) -> bool` / `(&mut self, mod_id: &str)` / `(&self) -> Option<&str>` | ✅（26.3 起标题屏上也能开关屏了） |
| 清单字段 | `horizon-mod-package/src/manifest.rs`：`capabilities` 必填、`side` 默认、`[properties]` 合法、`[native]` 只认 `game/horizon/mixins/module/mixin/loop/bridge/state/internals…` | ✅ 我们的 `horizon-mod.toml` 合法 |

`sdk.json` 的 `surface.changes`（相对上一版 7ec3f5b4 的 1304 条 diff）里，**碰到我们用到的名字**只有
`LevelHost::tags`（新增支持 wasm 层的默认实现）、`PlayersHost::acting_player`（新增只读方法）、
`ClientHost::mod_screen_open/close`（放开了 WorldOnly）——**全是加法**，没有改名/删除。

---

## M2.1：第一次真跑 CI 抓到的两个问题

### 1) `data/quests/core.json` 的路径不合法（`cargo horizon-mod check` 第 0 秒就退出）

CI 日志原文：

```
error: data/quests/core.json: a mod adds files in its own namespaces (data/starguide/ and those
listed in namespaces), to vanilla and convention (c) tags, to the villagers' work-block tags
(data/horizon/tags/block/villager_secondary_poi/<job>.json, <job> of [a-z0-9_]), to the
golem-head tag (data/horizon/tags/block/golem_heads.json), or to vanilla's atlases
```

`Package::read` 阶段就拒绝：模组的 `data/` 只能落在**自己的命名空间**（`data/starguide/…`）或那几类白名单路径里，
`data/quests/…` 的 `quests` 不是我们的命名空间（`horizon-mod.toml` 只声明了 `id = "starguide"`，没有 `namespaces`）。

**修法**：把任务包挪进自己的命名空间 —— `data/quests/core.json` → **`data/starguide/quests/core.json`**，
所有引用（`README.md` / `ci.yml` / `tools/validate_pack.py` / `tools/gen_pack_rs.py` / `src/quest.rs` / `src/pack_gen.rs` / 设计方案）
一起改。`tools/push_github.py` 补了 `--delete`，因为 GitHub 的树 API 里「删文件」是在新树里写 `sha: null`。

> 也可以在 `horizon-mod.toml` 写 `namespaces = ["quests"]` 了事，但挪进自己的命名空间更干净，也不污染别的命名空间。

### 2) 显示上的坑（CI 脚本本身）

- 步骤的 `continue-on-error: true` 会让 GitHub 把该步的 `conclusion` 显示成 **success**，真正失败的是下一个步骤
  → 第一次看起来像「`cargo test` 挂了」，其实是 `check` 挂了。现在汇总步骤会明确列出三步各自的 `outcome`，
  失败时把日志末尾 80 行写进 **Step Summary**（公开页面可见）+ `::error` 注解（带最后 10 行）。
- `cargo ... | tee log` 配 `|| true` 会把 `outcome` 永远是 success；现在用 `rc=0; ... || rc=$?; exit $rc` 显式传退出码。
- 拉 job 日志的 API 会 302 到带签名的 blob 地址，**重定向时要把 `Authorization` 头去掉**，否则 Azure 返回 401
  （我第一版的 watcher 就是被这个 401 骗了，以为 token 被作废）。

### 3) 第一次跑的时间账（优化前 → 优化后）

| 步骤 | 第一次 | 之后（有缓存） |
| --- | --- | --- |
| `cargo install cargo-horizon-mod` | **8 分 8 秒** | 跳过（缓存 `~/.cargo/bin/cargo-horizon-mod`） |
| `.horizon/sdk` 下载 | — | 缓存（key 含 `HORIZON_REV`） |
| 预编译 slices / 签名列表（`~/.horizon`） | — | 缓存（`HORIZON_HOME=/home/runner/.horizon`） |
| `target` + cargo 依赖 | — | 缓存（key 只看清单文件，配合 `restore-keys`，改源码也复用） |

### 4) `rust-toolchain.toml` 被包规则拒了（M2.2）

```
error: unexpected package path: rust-toolchain.toml
```

`horizon-mod-package/src/manifest.rs` 的 `Package::directory_files`（读源码目录时）：

- 跳过 `.git` / `target` / `.horizon` 三个目录，以及 `assets/` `data/`（它们单独走内容读取）；
- 只收 `source_file(name)` 的文件：`Cargo.toml`、`Cargo.lock`、`build.rs`、`src/**.{rs,toml}`、根目录的 `README*/LICENSE*/LICENCE*/COPYING*/NOTICE*`；
- **其他 `.rs` 或 `.toml`（除了 `horizon-mod.toml`）一律报 `unexpected package path`**；
- 其余后缀（`.md`、`.py`、`.yml`、`.json`、`.gitignore` …）被默默忽略 ⇒ 不会进 `.hmod`，也不报错。

所以：`rust-toolchain.toml` 删掉（CI 里 `rustup toolchain install 1.99.1` + `rustup default` 已能钉住工具链）；
`tools/`、`.github/`、`docs-api-notes.md`、教程、`.gitignore` 都能留在仓库里。

---

## M2.3：第一次全绿（2026-12-27）

运行 `52065269717`（commit `67006386`）在三步上全部通过：

| 步骤 | 结果 |
| --- | --- |
| `cargo horizon-mod check --uses` | ✅ host `cargo check` + `wasm32-unknown-unknown` `cargo check` 都过 |
| `cargo test` | ✅ **72 passed; 0 failed** |
| `cargo horizon-mod build` | ✅ `target/horizon-mod/starguide.hmod`（111 556 B，49 个条目）+ `native/c666da0ce8ba/libmod_starguide.so`（14 条 dead-code 警告） |

从 check 到 build 全程 **约 1 分 20 秒**（缓存命中：`cargo-horizon-mod` 二进制、`.horizon/sdk` + `~/.horizon` 预编译 slices、`target` 1.1 GB）。

### 一路上被真编译抓到的 4 个错（都是静态 lint 看不出的）

1. **`impl Hooks` 里多了两个非 trait 方法**（`queue_cmd` / `chart_input`）→ 挪回 `impl Starguide`（M2.0）。
2. **`CommandInvocation.literals: Vec<String>`**（不是 `Vec<&str>`）→ `.copied()` 不成立，match 要 `&str`：三处改成 `map(String::as_str)`。
3. **测试代码里 `current_required(QUESTS[i], …)` 少了 `&`**（1 个 E0308）+ 1 个 `unused mut`。
4. **`inv::diff` 的语义 bug**：「没有快照」和「快照是空背包」 indistinguishable ⇒ 改签名 `diff(prev: Option<&[Slot]>, cur)`；`LAST_INV.get(..)` 返回的是 `Result<Vec<Slot>, &AttachmentError>`（`.ok()` 再 `as_deref()`）。

### 包规则里另两条踩坑（M2.1/M2.2）

- `data/` 只能放自己的命名空间：`data/starguide/…`（`data/quests/…` 被拒）。
- 根目录不能再有 `.toml`/`.rs`（`rust-toolchain.toml` 被拒）；`.md`/`.py`/`.yml`/`.gitignore` 会被忽略（不进 `.hmod`）。

### 产物里有什么

`starguide.hmod` = `horizon-mod.toml` + `Cargo.toml` + `Cargo.lock` + `README.md` + `src/*.rs`（15 个）+ `assets/starguide/…`（13）+ `data/starguide/…`（22）+ `uses.json`。
安装：把 `starguide.hmod` 放进游戏文件夹的 `horizon-mods/`，启动器允许原生代码即可。
