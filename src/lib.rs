//! 星引 Starguide —— Starling 原生模组
//!
//! 模块分工（除本文件外都是纯逻辑，都能 `cargo test`）：
//!
//! | 模块 | 作用 |
//! | --- | --- |
//! | `quest` | 数据模型（目标 / 奖励 / 标签） |
//! | `state` | `PlayerState`：位集 + 活跃步骤 + 一次性标记 |
//! | `persist` | 附件 ↔ blob 的编解码（只用 `Int` / `ByteArray`） |
//! | `bounty` | 委托：限时 / 按权重抽 / 压区间目标与奖励 |
//! | `engine` | 触发匹配 + 状态机（当前必需步、可选步并行、星核自动点亮） |
//! | `reward` | 任务奖励 → 状态（星屑/星辉）+ 原版命令（经验/物品/效果/配方） |
//! | `inv` | 背包差分（`have` 当前数 / `obtain` 正增量） |
//! | `focus` | 「现在该看哪一步」的唯一答案（HUD / 命令 / 星图共用） |
//! | `hints` | 三级提示节奏（60 秒 → 做法，120 秒 → 配方，3 天 → 💡，7 天拉满） |
//! | `ui` | 星图 / HUD 布局与命中测试 |
//! | `pack_gen` | 生成的任务静态表 |
//! | `tag_gen` | 生成的标签静态表（只含 `starguide:*` 自己的标签） |
//!
//! 数据流只有一个入口（一次事件 = 一次附件读写）：
//!
//! ```text
//! 钩子 → pump(host, player, &[Trig]) ─→ STATE.get
//!                                     ├─ engine::apply_trigger  触发 → 计数 → 完成
//!                                     ├─ grant_rewards          星屑 / 星辉 + 奖励命令
//!                                     ├─ tick_hint              要不要升级提示
//!                                     ├─ STATE.set              只在真的变了时写
//!                                     └─ celebrate + show_hint  actionbar / 音效 / 广播
//! ```
//!
//! 钩子签名 / 事件字段 / host 方法名都按 `arismoko/horizon` 的真实源码与可编译示例核对过
//! （见 `docs-api-notes.md` 的「已核对」表）。

#![deny(unsafe_code)]

mod bounty;
mod chart;
mod engine;
mod focus;
mod hints;
mod inv;
mod pack_gen;
mod persist;
mod quest;
mod reward;
mod state;
mod tag_gen;
mod ui;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

// 钩子事件类型有 700+ 个，漏 import 一个就编译不过（M1 初稿就漏了 13 个事件类型）——
// 整包导入最省心，也不必跟着 SDK 增删名字。
use mod_api::*;

// 星图屏的按钮：按钮自带文字（客户端翻译），不用自己调绘制文字的 API
use mod_api::client::widgets::{Button, Outcome, WidgetId, Widgets};

use engine::Trig;
use state::PlayerState;

/// 模组 id（= horizon-mod.toml 的 id = 设置的命名空间）。
pub const ID: &str = "starguide";
/// 模组屏幕 id。
pub const SCREEN: &str = "starguide";
/// 星图仪物品。
pub const CHART_ITEM: &str = "starguide:chart";

// ============================================================================
// 附件：进度状态
// ============================================================================

fn get_int(c: &Compound, k: &str) -> Option<i32> {
    match c.get(&k.into()) {
        Some(Tag::Int(n)) => Some(*n),
        _ => None,
    }
}

/// `Tag::ByteArray(Vec<u8>)`（`crates/horizon-core/src/nbt.rs` 的 `enum Tag`）。
fn get_bytes(c: &Compound, k: &str) -> Option<Vec<u8>> {
    match c.get(&k.into()) {
        Some(Tag::ByteArray(b)) => Some(b.clone()),
        _ => None,
    }
}

fn encode_state(st: &PlayerState) -> Result<Compound, AttachmentError> {
    let b = persist::to_blob(st);
    Ok([
        ("v".into(), Tag::Int(b.v)),
        ("ch".into(), Tag::Int(b.ch)),
        ("done".into(), Tag::ByteArray(b.done)),
        ("boons".into(), Tag::Int(b.boons)),
        ("dust".into(), Tag::Int(b.dust)),
        ("trk".into(), Tag::Int(b.trk)),
        ("days".into(), Tag::Int(b.days)),
        ("qn".into(), Tag::Int(b.qn)),
        ("fl".into(), Tag::Int(b.flags)),
        ("act".into(), Tag::ByteArray(b.act)),
        ("bty".into(), Tag::ByteArray(b.bty)),
    ]
    .into())
}

fn decode_state(c: &Compound) -> Result<PlayerState, AttachmentError> {
    let mut b = persist::StateBlob::default();
    b.v = get_int(c, "v").ok_or(AttachmentError::Decode)?;
    b.ch = get_int(c, "ch").unwrap_or(0);
    b.done = get_bytes(c, "done").unwrap_or_default();
    b.boons = get_int(c, "boons").unwrap_or(0);
    b.dust = get_int(c, "dust").unwrap_or(0);
    b.trk = get_int(c, "trk").unwrap_or(-1);
    b.days = get_int(c, "days").unwrap_or(0);
    b.qn = get_int(c, "qn").unwrap_or(0);
    b.flags = get_int(c, "fl").unwrap_or(0); // 旧存档没有这条 → 0，等价于「还没发过星图仪」
    b.act = get_bytes(c, "act").unwrap_or_default();
    b.bty = get_bytes(c, "bty").unwrap_or_default();
    Ok(persist::from_blob(&b))
}

/// 每玩家的进度。`sync: true` ⇒ 客户端能直接读（HUD / 星图不用自定义网络包）。
static STATE: AttachmentType<PlayerState> = AttachmentType {
    namespace: ID,
    name: "state",
    default: PlayerState::default,
    codec: Some(AttachmentCodec { encode: encode_state, decode: decode_state }),
    copy_on_death: true,
    sync: true,
};

/// 上一次看到的背包快照。**只存内存**：无 codec（不落盘）、不同步、不跨重启。
///
/// 还没有快照时 `LAST_INV.get` 回 `None` → `inv::diff(None, …)` 把现状当 `have`、不报 `gained`——
/// 正好就是「登录时背包里已有的东西不算刚刚获得」；`Some(空)` 则是「上一帧真的丢光了」，照常算增量。
static LAST_INV: AttachmentType<Vec<inv::Slot>> = AttachmentType {
    namespace: ID,
    name: "inv",
    default: Vec::new,
    codec: None,
    copy_on_death: false,
    sync: false,
};

// ============================================================================
// 设置
// ============================================================================

fn settings() -> [SettingSpec; 5] {
    [
        SettingSpec::toggle("hud_shown", "starguide.setting.hud_shown", true)
            .tooltip("starguide.setting.hud_shown.tooltip"),
        SettingSpec::toggle("hud_compact", "starguide.setting.hud_compact", false)
            .tooltip("starguide.setting.hud_compact.tooltip"),
        SettingSpec::toggle("sfx", "starguide.setting.sfx", true)
            .tooltip("starguide.setting.sfx.tooltip"),
        SettingSpec::toggle("hints", "starguide.setting.hints", true)
            .tooltip("starguide.setting.hints.tooltip"),
        SettingSpec::toggle("big_text", "starguide.setting.big_text", false)
            .tooltip("starguide.setting.big_text.tooltip"),
    ]
}

// ============================================================================
// 运行时
// ============================================================================

/// 星图屏上一个控件的行为。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// 切到第 n 章
    Chip(usize),
    /// 选中本章第 n 个节点
    Node(usize),
    /// 追踪选中的任务
    Track,
    /// 问提示
    Hint,
    /// 关屏
    Close,
    /// 只显示，不响应（标题行 / 步骤行）
    Info,
}

/// 星图屏的客户端状态：控件 + 一份同步过来的进度副本。
struct ChartUi {
    /// 服务器同步过来的进度（`client_tick_pre` 刷新）
    state: Option<PlayerState>,
    chapter: usize,
    selected: usize,
    /// 上次建控件时的指纹：(章, 选中, 进度指纹, 屏宽)。不一样就重建。
    built: Option<(usize, usize, u64, i32)>,
    widgets: Widgets,
    acts: Vec<(WidgetId, Act)>,
}

impl Default for ChartUi {
    fn default() -> Self {
        Self {
            state: None,
            chapter: 0,
            selected: 0,
            built: None,
            widgets: Widgets::new(),
            acts: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct Starguide {
    /// 客户端：关屏请求（输入钩子只能读 host）
    close_screen: AtomicBool,
    /// 客户端：待发命令（输入钩子只拿到 `&dyn ClientHost`，`send_chat` 要 `&mut`；
    /// 所以按钮动作先排队，下一 tick 的 `client_tick_pre` 里发）
    pending: Mutex<Option<String>>,
    /// 服务端 tick 计数（= 1/20 秒一格；提示节奏、每日计数都用它）
    clock: AtomicU32,
    ui: Mutex<ChartUi>,
}

/// 一次 `pump` 里发生的委托事件（完成 / 过期），给表现层说一声用。
#[derive(Default)]
struct BountyNews {
    /// 完成的委托（`BOUNTIES` 下标）
    done: Vec<u16>,
    /// 过期的委托（`BOUNTIES` 下标）
    expired: Vec<u16>,
}

/// HUD 要画的东西（客户端从同步进度里算出来）。
struct HudView {
    /// 章节下标
    chapter: usize,
    /// `★ 石制工具`
    title: Text,
    /// `做出木镶`
    step: Text,
    /// 当前步已计数 / 需要
    cur: u32,
    need: u32,
    /// 任务内已完成的必需步 / 必需步总数
    done: u32,
    total: u32,
}

/// 这次要发给玩家的一条提示。
struct Hint {
    /// lang key：`starguide.hint.<quest>.<step>.{0,1,2}`
    key: String,
    /// 1 = 方向（HUD 自带，不发消息），2 = 做法（actionbar），3 = 配方（聊天栏）
    level: u8,
}

/// 玩家 → 附件持有者。
///
/// 每次用都现做一个：文档例子里 `COUNTER.get(host, Holder::Level)` / `.set(host, Holder::Level, ..)`
/// 也是每次重新构造的，不把 `Holder` 当 Copy 用。
fn holder_of(player: PlayerRef) -> Holder {
    Holder::Player(player.uuid())
}

impl Starguide {
    fn now(&self) -> u32 {
        self.clock.load(Ordering::Relaxed)
    }

    /// 一次事件的总入口：**读一次状态、写一次状态**。
    ///
    /// `trigs` 为空 = 心跳（`server_tick` 每秒一次）：仍然会结算星核、
    /// 推进提示计时、把「持有」类目标再喂一遍。
    fn pump(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        trigs: &[Trig<'_>],
    ) -> engine::Progress {
        let Ok(mut st) = STATE.get(host, holder_of(player)) else {
            return engine::Progress::new();
        };
        let before = st.clone();
        let now = self.now();

        let mut p = engine::Progress::new();
        let mut news = BountyNews::default();
        {
            // 只读借 host 去查标签，出了这个块才轮到 STATE.set
            let h: &dyn ServerHost = &*host;
            for t in trigs {
                let d = engine::apply_trigger(&mut st, t, &|tag, id| tag_match(h, tag, id), now);
                p.merge(d);
                // 同一份触发也喂给委托槽
                news.done
                    .extend(bounty::advance(&mut st.bounties, t, &|tag, id| tag_match(h, tag, id)));
            }
        }
        if trigs.is_empty() {
            // 没有触发也要走一遍结算：跨章门 / 星核在等的东西靠这一路
            p.merge(engine::settle(&mut st, now));
            // 心跳（1 Hz）：委托计时往前走 20 tick
            news.expired.extend(bounty::expire(&mut st.bounties, 20));
        }

        let mut actions = self.grant_rewards(&mut st, &p);
        // 委托完成：星屑进状态，经验当成奖励命令发
        for bi in &news.done {
            if let Some(b) = pack_gen::BOUNTIES.get(*bi as usize) {
                let (dust, xp) = bounty::reward(b, (now as u64) ^ ((*bi as u64) << 8));
                st.dust = st.dust.saturating_add(dust as i32);
                if xp > 0 {
                    actions.push(reward::Action::Xp(xp));
                }
            }
        }
        let hint = self.tick_hint(&mut st, now);

        if st == before {
            return p;
        }
        let _ = STATE.set(host, holder_of(player), st);
        self.celebrate(host, player, &p, &actions, &news);
        self.show_hint(host, player, hint);
        p
    }

    /// 单触发简写。
    fn fire(&self, host: &mut dyn ServerHost, player: PlayerRef, trig: Trig<'_>) {
        let _ = self.pump(host, player, &[trig]);
    }

    /// 任务完成 → 奖励拆成两类：进状态的（星屑 / 星辉）和发命令的（经验 / 物品 / 效果 / 配方）。
    fn grant_rewards(&self, st: &mut PlayerState, p: &engine::Progress) -> Vec<reward::Action> {
        let mut actions = Vec::new();
        for qi in &p.quests_done {
            if let Some(q) = pack_gen::QUESTS.get(*qi as usize) {
                actions.extend(reward::plan(q));
            }
        }
        let dust = reward::currency_of(&actions);
        if dust != 0 {
            st.dust = st.dust.saturating_add(dust);
        }
        for boon in reward::boons_of(&actions) {
            if let Some(bi) = quest::boon_index(boon) {
                st.grant_boon(bi);
            }
        }
        actions
    }

    /// 卡关提示：这一步多久没进展 → 现在该给到几级。
    ///
    /// 一次最多返回一条（被追踪的任务优先），避免同一秒刷好几条。
    fn tick_hint(&self, st: &mut PlayerState, now: u32) -> Option<Hint> {
        let mut quests: Vec<u16> = st.active.iter().map(|a| a.quest).collect();
        quests.sort_unstable();
        quests.dedup();
        if st.track >= 0 {
            let t = st.track as u16;
            if quests.contains(&t) {
                quests.retain(|q| *q == t);
            }
        }
        for qi in quests {
            let Some(q) = pack_gen::QUESTS.get(qi as usize) else { continue };
            let Some(si) = engine::current_required(q, st, qi) else { continue };
            let Some((elapsed, shown)) = st
                .active
                .iter()
                .find(|a| a.quest == qi && a.step == si as u8)
                .map(|a| (now.saturating_sub(a.started), a.hinted))
            else {
                continue;
            };
            let Some(level) = hints::escalation(elapsed, shown) else { continue };
            st.step_mut(qi, si as u8, now).hinted = level;
            if level < 2 {
                // 1 级 = HUD 上那行目标文本本身，不用再发消息
                continue;
            }
            let key = hints::key(q.id, &q.steps[si].id, level);
            return Some(Hint { key, level });
        }
        None
    }

    fn show_hint(&self, host: &mut dyn ServerHost, player: PlayerRef, hint: Option<Hint>) {
        let Some(h) = hint else { return };
        let text = Text::translate(
            "starguide.msg.hint",
            vec![Text::translate(&h.key, vec![])],
        );
        if h.level >= 3 {
            let _ = player.tell(host, text);
            self.run_as(
                host,
                player,
                "/playsound minecraft:entity.experience_orb.pickup player @s ~ ~ ~ 0.6 1.2",
            );
        } else {
            let _ = player.action_bar(host, text);
        }
    }

    /// 表现层：全部走原版命令 + 原版文本组件（与资源包 / 多人 / 原版客户端一致）。
    fn celebrate(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        p: &engine::Progress,
        actions: &[reward::Action],
        news: &BountyNews,
    ) {
        // ① 奖励里能变成命令的（经验 / 物品 / 效果 / 解锁配方）——以玩家身份执行，@s 就是他
        for cmd in reward::commands(actions) {
            self.run_as(host, player, &cmd);
        }
        // ② 步骤完成：actionbar 说清「刚做了什么」
        for (quest, step) in &p.steps_done {
            let Some(q) = pack_gen::QUESTS.get(*quest as usize) else { continue };
            let Some(s) = q.steps.get(*step as usize) else { continue };
            let text = Text::translate(
                "starguide.msg.step_done",
                vec![Text::translate(&format!("starguide.step.{}.{}", q.id, s.id), vec![])],
            );
            let _ = player.action_bar(host, text);
        }
        // ③ 任务完成：actionbar + 升级音效
        for quest in &p.quests_done {
            let Some(q) = pack_gen::QUESTS.get(*quest as usize) else { continue };
            let text = Text::translate(
                "starguide.msg.quest_done",
                vec![Text::translate(&format!("starguide.quest.{}.title", q.id), vec![])],
            );
            let _ = player.action_bar(host, text);
            self.run_as(
                host,
                player,
                "/playsound minecraft:entity.player.levelup player @s ~ ~ ~ 1 1.4",
            );
        }
        // ④ 章节点亮：全服广播 + 烟花
        for ci in &p.chapters_lit {
            let Some(ch) = pack_gen::CHAPTERS.get(*ci as usize) else { continue };
            let name = Text::translate(&format!("starguide.chapter.{}", ch.id), vec![]);
            let _ = host
                .messages()
                .broadcast(Text::translate("starguide.msg.chapter_lit", vec![name]));
            self.run_console(host, "execute at @a run summon minecraft:firework_rocket ~ ~2 ~");
        }
        // ⑤ 委托：完成 / 过期都说一声
        for bi in &news.done {
            let Some(b) = pack_gen::BOUNTIES.get(*bi as usize) else { continue };
            let title = Text::translate(&format!("starguide.bounty.{}.title", b.id), vec![]);
            let _ = player.tell(host, Text::translate("starguide.msg.bounty_done", vec![title]));
        }
        for bi in &news.expired {
            let Some(b) = pack_gen::BOUNTIES.get(*bi as usize) else { continue };
            let title = Text::translate(&format!("starguide.bounty.{}.title", b.id), vec![]);
            let _ = player.tell(
                host,
                Text::translate("starguide.msg.bounty_expired_name", vec![title]),
            );
        }
    }

    /// 以玩家身份执行一条命令：`@s` / `~` 都是他（文档：`entity.run_command_with_output`）。
    fn run_as(&self, host: &mut dyn ServerHost, player: PlayerRef, cmd: &str) {
        let _ = player
            .entity()
            .run_command_with_output(host, cmd, PermissionLevel::Gamemasters);
    }

    /// 控制台身份执行（权限 4）。
    fn run_console(&self, host: &mut dyn ServerHost, cmd: &str) {
        let _ = host.commands().run_command(cmd);
    }

    /// 背包差分 → `have`（当前总数）+ `gained`（正增量）。
    ///
    /// 只用文档明写的 `PlayerRef::inventory_slots(host)`（非空槽、槽号 0..42），
    /// 所以不依赖 `player_inventory_changed` 的事件字段形状。
    fn poll_inventory(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        have: &mut Vec<(String, u32)>,
        gained: &mut Vec<(String, u32)>,
    ) {
        let Some(cur) = snapshot_inv(host, player) else { return };
        let prev = LAST_INV.get(host, holder_of(player)).ok(); // Result<Vec<Slot>, &AttachmentError> → Option
        let d = inv::diff(prev.as_deref(), &cur);
        // have 每次都喂：任务后接上时，「你本来就有的东西」也要能算数
        *have = d.have;
        *gained = d.gained;
        if prev.as_deref() != Some(cur.as_slice()) {
            let _ = LAST_INV.set(host, holder_of(player), cur);
        }
    }

    /// 从客户端缓存的同步进度算出 HUD 要画的东西；没有进行中的任务 → None。
    fn hud_view(&self) -> Option<HudView> {
        let u = self.ui.lock().ok()?;
        let st = u.state.as_ref()?;
        let f = focus::focus(st)?;
        let q = pack_gen::QUESTS.get(f.quest as usize)?;
        let step = q.steps.get(f.step as usize)?;
        let (done, total) = focus::step_progress(q, st, f.quest);
        let title = Text::translate(
            "starguide.hud.title",
            vec![Text::translate(&format!("starguide.quest.{}.title", q.id), vec![])],
        );
        let step_text = Text::translate(&format!("starguide.step.{}.{}", q.id, step.id), vec![]);
        Some(HudView {
            chapter: f.chapter,
            title,
            step: step_text,
            cur: f.cur,
            need: f.need,
            done,
            total,
        })
    }

    /// 没有进行中的任务时 HUD 那行字：全部完成 / 暂时没有。
    fn hud_idle_key(&self) -> &'static str {
        let all = self
            .ui
            .lock()
            .ok()
            .and_then(|u| {
                u.state
                    .as_ref()
                    .map(|st| st.quests_done as usize >= pack_gen::QUESTS.len())
            })
            .unwrap_or(false);
        if all {
            "starguide.hud.all_done"
        } else {
            "starguide.hud.none"
        }
    }

    /// 记一条待发命令（下一 tick 由 `client_tick_pre` 用 `&mut dyn ClientHost` 发出去）。
    fn queue_cmd(&self, cmd: impl Into<String>) {
        if let Ok(mut p) = self.pending.lock() {
            *p = Some(cmd.into());
        }
    }

    /// 把一次输入喂给星图屏的控件，并执行被按下按钮的动作。
    fn chart_input(&self, host: &dyn ClientHost, input: impl FnOnce(&mut Widgets) -> Outcome) -> Flow {
        if host.mod_screen() != Some(SCREEN) {
            return Flow::Continue;
        }
        let Ok(mut guard) = self.ui.lock() else {
            return Flow::Continue;
        };
        let u = &mut *guard;
        let outcome = input(&mut u.widgets);
        if let Outcome::Pressed(id) = outcome {
            let act = u.acts.iter().find(|(wid, _)| *wid == id).map(|(_, a)| *a);
            match act {
                Some(Act::Chip(i)) => {
                    u.chapter = i;
                    u.selected = 0;
                    u.built = None; // 下一帧重建
                }
                Some(Act::Node(i)) => {
                    u.selected = i;
                    u.built = None;
                }
                Some(Act::Track) => {
                    // 客户端只发命令，服务端校验（客户端不自己改状态）
                    if let Some(qi) = chart::chapter_quests(u.chapter).get(u.selected) {
                        let q = &pack_gen::QUESTS[*qi as usize];
                        self.queue_cmd(format!("/starguide track {}", q.id));
                    }
                }
                Some(Act::Hint) => {
                    self.queue_cmd("/starguide hint".to_string());
                }
                Some(Act::Close) => {
                    // 输入钩子的 host 只读：记个标记，下一 tick 关屏
                    self.close_screen.store(true, Ordering::Relaxed);
                }
                Some(Act::Info) | None => {}
            }
        }
        if outcome.handled() {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

// ============================================================================
// 物品行为：星图仪（右键开星图）
// ============================================================================

/// `starguide:chart` 的行为：右键打开星图屏。
///
/// 客户端开屏；服务端不做事（返回 `None` = 让原版继续走完）。
/// 写法照官方示例 wasm-hello 的 `ItemPart`（`#[mod_api::horizon_part]`）。
struct ChartPart;

#[mod_api::horizon_part]
impl ItemPart for ChartPart {
    fn use_item(
        &self,
        host: HostSide<'_>,
        _event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        // `HostSide::Client(&mut dyn ClientHost)`（`backend.rs` 的 reborrow：`&mut **host`），
        // 所以这里能调 `mod_screen_open`。返回 None = 让原版继续走完这次使用。
        if let HostSide::Client(host) = host {
            if host.playing() && host.mod_screen() != Some(SCREEN) {
                host.mod_screen_open(SCREEN);
            }
        }
        None
    }
}

/// `starguide:hint_scroll`：右键换一条「做法」级提示，卷轴消耗 1。
struct HintScrollPart;

#[mod_api::horizon_part]
impl ItemPart for HintScrollPart {
    fn use_item(&self, host: HostSide<'_>, _event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        if let HostSide::Server(host) = host {
            use_and_consume(host, "/starguide hint", "starguide:hint_scroll");
        }
        None
    }
}

/// `starguide:skip_scroll`：右键跳过一条支线（奖励不发放），卷轴消耗 1。
struct SkipScrollPart;

#[mod_api::horizon_part]
impl ItemPart for SkipScrollPart {
    fn use_item(&self, host: HostSide<'_>, _event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        if let HostSide::Server(host) = host {
            use_and_consume(host, "/starguide skip", "starguide:skip_scroll");
        }
        None
    }
}

/// 服务端：以玩家身份跑一条命令，然后从背包扣掉 1 个物品。
///
/// 用原版 `/clear` 而不是直接改背包：不用碰 `ItemStack` 的复合结构，也走原版同步。
fn use_and_consume(host: &mut dyn ServerHost, cmd: &str, item: &str) {
    let Some(p) = host.players().acting_player() else { return };
    let _ = p
        .entity()
        .run_command_with_output(host, cmd, PermissionLevel::Gamemasters);
    let clear = format!("/clear @s {item} 1");
    let _ = p
        .entity()
        .run_command_with_output(host, &clear, PermissionLevel::Gamemasters);
}

// ============================================================================
// Hooks
// ============================================================================

#[mod_api::horizon_mod]
impl Hooks for Starguide {
    // ------------------------------ 注册 ------------------------------
    fn register(&self, r: &mut dyn Registrar, _ctx: &RegistrationContext) {
        let _ = r.register_custom_stat("quests_done");
        for s in settings() {
            let _ = r.register_setting(s);
        }
        // 星图仪：右键开屏（`data/starguide/horizon/item/chart.json` 声明的那个物品）
        let chart = r.item_key("starguide:chart");
        let _ = r.item_part(chart, ChartPart);
        let hint_scroll = r.item_key("starguide:hint_scroll");
        let _ = r.item_part(hint_scroll, HintScrollPart);
        let skip_scroll = r.item_key("starguide:skip_scroll");
        let _ = r.item_part(skip_scroll, SkipScrollPart);
    }

    // ------------------------------ 命令 ------------------------------
    fn register_commands(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut RegisterCommandsEvent<'_>,
    ) {
        // `RegisterCommandsEvent.commands: Vec<Command>`（server-commands.md 的示例同款）
        event.commands.extend([
            Command::new("starguide progress"),
            Command::new("starguide hint"),
            Command::new("starguide track <quest:word>"),
            Command::new("starguide untrack"),
            Command::new("starguide bounty"),
            Command::new("starguide bounty take"),
            Command::new("starguide bounty drop <slot:int>"),
        ]);
    }

    fn run_mod_command(
        &self,
        host: &mut dyn ServerHost,
        event: &mut RunModCommandEvent<'_>,
    ) -> Flow {
        // `CommandInvocation { literals: Vec<String>, arguments: Vec<CommandArgument>, .. }`
        // （`crates/horizon-mod-vocab/src/command/mod.rs`）
        let cmd = &event.command;
        if cmd.literals.first().map(String::as_str) != Some("starguide") {
            return Flow::Continue;
        }
        let sub = cmd.literals.get(1).map(String::as_str).unwrap_or("");
        let Some(player) = source_player(event) else {
            let _ = host
                .commands()
                .feedback(Text::literal("starguide: 这条命令只能由玩家执行"));
            return Flow::Cancel;
        };
        let Ok(mut st) = STATE.get(host, holder_of(player)) else {
            return Flow::Cancel;
        };

        match sub {
            "progress" => {
                let msg = format!(
                    "星引：任务 {}/{} · 星屑 {} · 已点亮 {}/{} 宿 · 存活 {} 天",
                    st.quests_done,
                    pack_gen::QUESTS.len(),
                    st.dust,
                    st.chapters.count_ones(),
                    pack_gen::CHAPTERS.len(),
                    st.days,
                );
                let _ = player.tell(host, Text::literal(msg));
                // 下一步：和 HUD / 星图用同一个 focus()，不会两处说法不一
                if let Some(f) = focus::focus(&st) {
                    let q = &pack_gen::QUESTS[f.quest as usize];
                    let step = &q.steps[f.step as usize];
                    let (done, total) = focus::step_progress(q, &st, f.quest);
                    let text = Text::translate(
                        "starguide.msg.next",
                        vec![
                            Text::translate(&format!("starguide.step.{}.{}", q.id, step.id), vec![]),
                            Text::literal(f.cur.to_string()),
                            Text::literal(f.need.to_string()),
                            Text::literal(focus::bar(done, total, 6)),
                        ],
                    );
                    let _ = player.tell(host, text);
                }
            }
            "hint" => {
                let mut said = false;
                let mut quests: Vec<u16> = st.active.iter().map(|a| a.quest).collect();
                quests.sort_unstable();
                quests.dedup();
                for qi in quests {
                    let Some(q) = pack_gen::QUESTS.get(qi as usize) else { continue };
                    let Some(si) = engine::current_required(q, &st, qi) else { continue };
                    let step = &q.steps[si];
                    // 手动问提示：直接给「做法」（2 级），不用等到卡关
                    let text = Text::translate(
                        "starguide.msg.hint",
                        vec![Text::translate(&hints::key(q.id, step.id, 2), vec![])],
                    );
                    let _ = player.tell(host, text);
                    said = true;
                }
                if !said {
                    let _ = player.tell(host, Text::translate("starguide.msg.hint_none", vec![]));
                }
            }
            "track" => {
                let want = arg_word(event, "quest").unwrap_or_default();
                match engine::quest_index(&want) {
                    None => {
                        let text =
                            Text::translate("starguide.msg.not_found", vec![Text::literal(want)]);
                        let _ = player.tell(host, text);
                    }
                    Some(qi) => {
                        let q = &pack_gen::QUESTS[qi as usize];
                        if st.is_done(qi as usize) {
                            let _ = player.tell(host, Text::translate("starguide.ui.completed", vec![]));
                        } else if !engine::is_active(&st, qi) {
                            let _ = player.tell(host, Text::translate("starguide.msg.locked", vec![]));
                        } else {
                            st.track = qi as i32;
                            let title = Text::translate(&format!("starguide.quest.{}.title", q.id), vec![]);
                            let _ = STATE.set(host, holder_of(player), st);
                            let _ = player.tell(
                                host,
                                Text::translate("starguide.ui.tracking", vec![title]),
                            );
                        }
                    }
                }
            }
            "untrack" => {
                st.track = -1;
                let _ = STATE.set(host, holder_of(player), st);
            }
            "bounty" => match cmd.literals.get(2).map(String::as_str) {
                Some("take") => {
                    let seed = self.now() as u64;
                    let used = st.bounties.iter().filter(|s| !s.is_empty()).count();
                    if used >= bounty::SLOTS {
                        let _ = player.tell(host, Text::translate("starguide.msg.bounty_full", vec![]));
                    } else {
                        match bounty::roll(&st, &st.bounties, seed) {
                            None => {
                                let _ = player.tell(host, Text::translate("starguide.msg.bounty_none", vec![]));
                            }
                            Some(bi) => {
                                if bounty::take(&mut st.bounties, bi, seed).is_some() {
                                    let b = &pack_gen::BOUNTIES[bi as usize];
                                    let title =
                                        Text::translate(&format!("starguide.bounty.{}.title", b.id), vec![]);
                                    let _ = STATE.set(host, holder_of(player), st);
                                    let _ = player.tell(
                                        host,
                                        Text::translate("starguide.msg.bounty_taken", vec![title]),
                                    );
                                }
                            }
                        }
                    }
                }
                Some("drop") => {
                    let n = arg_int(event, "slot").unwrap_or(0);
                    let idx = (n.max(1) as usize) - 1;
                    let slot = st.bounties.get(idx).copied().unwrap_or_default();
                    if slot.is_empty() {
                        let _ = player.tell(
                            host,
                            Text::translate("starguide.msg.not_found", vec![Text::literal(n.to_string())]),
                        );
                    } else if let Some(b) = pack_gen::BOUNTIES.get(slot.index as usize) {
                        let title = Text::translate(&format!("starguide.bounty.{}.title", b.id), vec![]);
                        st.bounties[idx] = bounty::Slot::default();
                        let _ = STATE.set(host, holder_of(player), st);
                        let _ = player.tell(
                            host,
                            Text::translate("starguide.msg.bounty_dropped", vec![title]),
                        );
                    }
                }
                _ => {
                    // 列一下：槽号 / 委托名 / 进度 / 剩余分钟
                    let mut any = false;
                    for (i, s) in st.bounties.iter().enumerate() {
                        if s.is_empty() {
                            continue;
                        }
                        let Some(b) = pack_gen::BOUNTIES.get(s.index as usize) else { continue };
                        let title = Text::translate(&format!("starguide.bounty.{}.title", b.id), vec![]);
                        let (cur, need) = s.first();
                        let text = Text::translate(
                            "starguide.msg.bounty_line",
                            vec![
                                Text::literal((i + 1).to_string()),
                                title,
                                Text::literal(cur.to_string()),
                                Text::literal(need.to_string()),
                                Text::literal(s.minutes_left().to_string()),
                            ],
                        );
                        let _ = player.tell(host, text);
                        any = true;
                    }
                    if !any {
                        let _ = player.tell(host, Text::translate("starguide.msg.bounty_none", vec![]));
                    }
                }
            },
            "skip" => {
                // 只能跳支线：被追踪的支线优先，否则第一条活跃支线（主线是引导主线，不能跳）
                let mut pick: Option<u16> = None;
                if st.track >= 0 {
                    let t = st.track as u16;
                    if is_skippable(&st, t) {
                        pick = Some(t);
                    }
                }
                if pick.is_none() {
                    pick = (0..pack_gen::QUESTS.len() as u16).find(|qi| is_skippable(&st, *qi));
                }
                match pick {
                    None => {
                        let _ = player.tell(host, Text::translate("starguide.msg.skip_not_allowed", vec![]));
                    }
                    Some(qi) => {
                        let q = &pack_gen::QUESTS[qi as usize];
                        if st.mark_done_quiet(qi as usize) {
                            st.drop_active(qi);
                            if st.track == qi as i32 {
                                st.track = -1;
                            }
                            let _ = STATE.set(host, holder_of(player), st);
                            let title = Text::translate(&format!("starguide.quest.{}.title", q.id), vec![]);
                            let _ = player.tell(host, Text::translate("starguide.msg.skipped", vec![title]));
                            // 跳过后立刻结算：星核 / 后继任务该亮的亮
                            let _ = self.pump(host, player, &[]);
                        }
                    }
                }
            }
            _ => {}
        }
        Flow::Cancel
    }

    fn register_client_commands(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut RegisterClientCommandsEvent<'_>,
    ) {
        event.commands.push(Command::new("xg"));
    }

    fn command(&self, host: &mut dyn ClientHost, event: &mut CommandEvent<'_>) -> Flow {
        let name = event.command.split_whitespace().next().unwrap_or("");
        if name != "xg" {
            return Flow::Continue;
        }
        if host.mod_screen() != Some(SCREEN) {
            host.mod_screen_open(SCREEN);
        }
        Flow::Cancel
    }

    // ------------------------------ 客户端 UI ------------------------------
    fn input_key(&self, host: &mut dyn ClientHost, event: &mut InputKeyEvent<'_>) {
        if event.action == KeyAction::Press && event.key == "key.keyboard.k" && host.playing() {
            if host.mod_screen() == Some(SCREEN) {
                host.mod_screen_close(SCREEN);
            } else {
                host.mod_screen_open(SCREEN);
            }
        }
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        if self.close_screen.swap(false, Ordering::Relaxed) && host.mod_screen() == Some(SCREEN) {
            host.mod_screen_close(SCREEN);
        }
        // 星图屏上按的「追踪 / 提示」：这里才拿得到 `&mut dyn ClientHost`，`send_chat` 是可变方法
        // （`NetworkClientHost::send_chat(&mut self, &str)`）。
        let cmd = self.pending.lock().ok().and_then(|mut p| p.take());
        if let Some(cmd) = cmd {
            if host.playing() {
                let _ = host.send_chat(&cmd);
            }
        }
        // 星图屏要显示「哪条在跑、第几步」：客户端每 tick 拿一份同步副本缓起来
        if host.playing() {
            if let Some(st) = client_state(host) {
                if let Ok(mut u) = self.ui.lock() {
                    if u.state.as_ref() != Some(&st) {
                        u.state = Some(st);
                    }
                }
            }
        }
    }

    /// 星图屏：算布局 → 画底与星座 → 建控件（按钮自带文字）→ 画控件。
    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if host.mod_screen() != Some(SCREEN) {
            return;
        }
        let [w, h] = event.draw.size();
        let Ok(mut guard) = self.ui.lock() else { return };
        let u = &mut *guard;
        let chapter = u.chapter.min(pack_gen::CHAPTERS.len().saturating_sub(1));
        u.chapter = chapter;
        let nodes: &[[f32; 2]] = pack_gen::CHAPTERS.get(chapter).map(|c| c.nodes).unwrap_or(&[]);
        let layout = ui::star_chart([w, h], pack_gen::CHAPTERS.len(), nodes);

        // ① 底 + 三块面板
        event.draw.fill([0.0, 0.0, w, h], 0xE6_0B10_1E);
        event.draw.fill(
            [layout.top_bar.x, layout.top_bar.y, layout.top_bar.w, layout.top_bar.h],
            0x33_FFFFFF,
        );
        event.draw.fill(
            [layout.canvas.x, layout.canvas.y, layout.canvas.w, layout.canvas.h],
            0x14_FFFFFF,
        );
        event.draw.fill(
            [layout.detail.x, layout.detail.y, layout.detail.w, layout.detail.h],
            0x28_FFFFFF,
        );

        // ② 星座：连线画成点线（手上只有 fill，就用 2×2 小方块），节点画个亮点
        let edges = pack_gen::CHAPTERS.get(chapter).map(|c| c.edges).unwrap_or(&[]);
        for e in edges {
            let (Some(a), Some(b)) = (
                layout.node_pos.get(e[0] as usize),
                layout.node_pos.get(e[1] as usize),
            ) else {
                continue;
            };
            for (dx, dy) in ui::edge_dots(*a, *b, 18) {
                event.draw.fill([dx - 1.0, dy - 1.0, 2.0, 2.0], 0x66_9AD8_FF);
            }
        }
        for (nx, ny) in &layout.node_pos {
            event.draw.fill([*nx - 2.0, *ny - 2.0, 4.0, 4.0], 0xCC_CFE8_FF);
        }

        // 章节简介：`DrawContext::text` 收 `&str`，所以先让客户端把组件解析成字符串；
        // 超出画布就 `push_clip` / `pop_clip`（两者都回 `Result<(), GuiClipRefusal>`）。
        if let Some(ch) = pack_gen::CHAPTERS.get(chapter) {
            let blurb = Text::translate(&format!("starguide.chapter.{}.blurb", ch.id), vec![]);
            if let Ok(blurb) = host.text_string(&blurb) {
                if event
                    .draw
                    .push_clip([layout.canvas.x, layout.canvas.y, layout.canvas.w, 14.0])
                    .is_ok()
                {
                    event.draw.text(
                        &blurb,
                        [layout.canvas.x + 6.0, layout.canvas.y + 4.0],
                        0xFFB0_C4DC,
                        false,
                    );
                    let _ = event.draw.pop_clip();
                }
            }
        }

        // ③ 控件：进度 / 章节 / 选中 / 屏宽 变了就重建
        let tag = u.state.as_ref().map(chart::state_tag).unwrap_or(0);
        let want = (chapter, u.selected, tag, w as i32);
        if u.built != Some(want) {
            rebuild_chart(u, &layout, chapter);
            u.built = Some(want);
        }
        let _ = u.widgets.draw(&mut *event.draw, host, event.screen.mouse);
    }

    /// 鼠标按下：交给控件，按钮被按下就执行对应动作。
    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        let (at, button, modifiers) = (event.screen.mouse, event.button, event.modifiers);
        self.chart_input(host, |w| w.mouse_pressed(host, at, button, modifiers))
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        let button = event.button;
        self.chart_input(host, |w| w.mouse_released(button))
    }

    fn screen_mouse_dragged_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        let (at, button) = (event.screen.mouse, event.button);
        self.chart_input(host, |w| w.mouse_dragged(host, at, button))
    }

    /// HUD 追踪层：底板 + **真文字**（任务名 / 当前步与计数）+ 两条进度条。
    ///
    /// HUD 钩子是 `gui_render_post`，拿到的是 `event.batch`（`DrawContext`）：
    /// `fill(rect, argb)` / `fill_gradient(rect, top, bottom)` / `text(&str, [x, y], 0xAARRGGBB, shadow)`
    /// / `text_width(&str) -> f32`（`crates/horizon-mod-vocab/src/host/draw.rs`）。
    /// `text` 收 `&str`，所以组件先用 `ClientHost::text_string(&Text)` 解析。
    fn gui_render_post(&self, host: &dyn ClientHost, event: &mut GuiRenderPostEvent<'_>) {
        // `event.gui_hidden` 是 F1 的 HUD 隐藏（文档：一个模组自己决定要不要跟）；
        // 不在世界里也不画。
        if event.gui_hidden || !host.playing() || !host.setting_bool("hud_shown").unwrap_or(true) {
            return;
        }
        let compact = host.setting_bool("hud_compact").unwrap_or(false);
        // `event.batch` 是 `DrawContext`（`draw_contexts.rs` 把 `HudBatch` 的对外名字定成 DrawContext）：
        //   `fill(rect, argb)` / `fill_gradient(rect, top, bottom)` / `text(&str, [x, y], argb, shadow)`
        //   `text_width(&str) -> f32`
        // 文字参数是 `&str`，所以先用 `ClientHost::text_string(&Text)` 解析成字符串。
        let draw = &mut *event.batch;

        // 没有进行中的任务：一行灰字（「全部完成」或「暂无」）
        let Some(v) = self.hud_view() else {
            let line = Text::translate(self.hud_idle_key(), vec![]);
            let s = host.text_string(&line).unwrap_or_default();
            let w = draw.text_width(&s).clamp(48.0, 240.0) + 12.0;
            draw.fill([4.0, 4.0, w, 16.0], 0x8800_0000);
            draw.text(&s, [8.0, 7.0], 0xFFB0_B8C8, false);
            return;
        };

        // 紧凑模式 = 一行「★ 章节 步数」；否则两行（任务名 / 当前步）
        let (first, second) = if compact {
            let ch = pack_gen::CHAPTERS.get(v.chapter).map(|c| c.id).unwrap_or("dawn");
            let chapter = Text::translate(&format!("starguide.chapter.{ch}"), vec![]);
            let line = Text::translate(
                "starguide.hud.compact",
                vec![chapter, Text::literal(format!("{}/{}", v.done, v.total))],
            );
            (line, None)
        } else {
            let step = Text::translate(
                "starguide.hud.step",
                vec![v.step, Text::literal(format!("{}/{}", v.cur, v.need))],
            );
            (v.title, Some(step))
        };
        let first = host.text_string(&first).unwrap_or_default();
        let second = second.and_then(|t| host.text_string(&t).ok());

        // 底板宽度按文字量出来（标题长了也不会溢出去）
        let w1 = draw.text_width(&first).clamp(48.0, 240.0);
        let w2 = second.as_deref().map(|s| draw.text_width(s)).unwrap_or(0.0);
        let w = (w1.max(w2) + 14.0).max(72.0);
        let h = if compact { 16.0 } else { 38.0 };
        let r = ui::Rect::new(4.0, 4.0, w, h);

        draw.fill_gradient([r.x, r.y, r.w, r.h], 0xB410_1420, 0x9008_0C14);
        draw.text(&first, [r.x + 4.0, r.y + 3.0], 0xFFFF_FFFF, true);
        if let Some(second) = &second {
            draw.text(second, [r.x + 4.0, r.y + 15.0], 0xFFCF_E8FF, false);
            // 进度条：上 = 任务内必需步；下 = 当前步计数
            let bx = r.x + 4.0;
            let bw = (r.w - 8.0).max(4.0);
            let y1 = r.bottom() - 10.0;
            draw.fill([bx, y1, bw, 3.0], 0x55_FFFF_FF);
            let f1 = if v.total == 0 {
                1.0
            } else {
                (v.done as f32 / v.total as f32).clamp(0.0, 1.0)
            };
            draw.fill([bx, y1, (bw * f1).max(1.0), 3.0], 0xCC_7FD4_FF);
            let y2 = r.bottom() - 5.0;
            draw.fill([bx, y2, bw, 2.0], 0x44_FFFF_FF);
            let f2 = if v.need == 0 {
                1.0
            } else {
                (v.cur as f32 / v.need as f32).clamp(0.0, 1.0)
            };
            draw.fill([bx, y2, (bw * f2).max(1.0), 2.0], 0xAA_FFD4_66);
        }
    }

    // ------------------------------ 服务端：登录 / 时钟 ------------------------------
    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        // 事件字段：`player: u128`（uuid）、`name: &str`（greeter 示例同款）
        let Some(player) = host.player(event.player) else {
            return;
        };
        // ① 先结算一次：跨章门等待的东西、卡关提示，靠这一路推上来
        let _ = self.pump(host, player, &[]);
        // ② 星图仪：一辈子只给一次（flags 第 0 位）
        if let Ok(mut st) = STATE.get(host, holder_of(player)) {
            if !st.flag(state::FLAG_CHART) {
                st.set_flag(state::FLAG_CHART);
                let _ = STATE.set(host, holder_of(player), st);
                self.run_as(host, player, &format!("/give @s {} 1", CHART_ITEM));
                let _ = player.tell(host, Text::translate("starguide.msg.welcome", vec![]));
            }
        }
        // ③ 背包快照清零：登录时先把「现有的东西」当基线，之后才算获得
        let _ = LAST_INV.remove(host, holder_of(player));
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        // `server_tick` 每 tick 触发两次（start / end）：只认结束那一次，否则时钟走两倍。
        // 写法逐字来自可编译示例 `docs/modding/examples/wasm-hello`。
        if !matches!(event.phase, mod_api::ServerTickPhase::ServerTickEnd { .. }) {
            return;
        }
        let tick = self.clock.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        if tick % 20 != 0 {
            return; // 1 Hz
        }
        let day = tick % hints::DAY == 0;
        let players = host.players().server_players();
        for p in players {
            let mut have: Vec<(String, u32)> = Vec::new();
            let mut gained: Vec<(String, u32)> = Vec::new();
            self.poll_inventory(host, p, &mut have, &mut gained);

            // 位置 / 群系：三个目标（去过的群系、到达高度、离家距离）都靠这一路
            let pos = position_of(host, p);
            let biome = biome_of(host, p);
            let dist = distance_from_spawn(host, p);

            let mut trigs: Vec<Trig<'_>> = Vec::new();
            for (item, n) in &have {
                trigs.push(Trig::Have { item: item.as_str(), count: *n });
            }
            for (item, n) in &gained {
                trigs.push(Trig::Obtain { item: item.as_str(), gained: *n });
            }
            if let Some([_, y, _]) = pos {
                trigs.push(Trig::Y { y: y.floor() as i32 });
            }
            if let Some(b) = &biome {
                trigs.push(Trig::Biome { biome: b });
            }
            if let Some(blocks) = dist {
                trigs.push(Trig::Distance { blocks });
            }
            if day {
                trigs.push(Trig::Days { n: 1 });
            }
            let _ = self.pump(host, p, &trigs);
        }
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        // 状态不进合批：每个事件都已写回，这里只是把内存快照丢掉。
        // 事件字段是 `player: u128` + `name: &str`；内存快照 `LAST_INV` 留在附件里等过期即可。
        let _ = event;
        let _ = host;
    }

    // ------------------------------ 服务端：触发钩子 ------------------------------
    // 每个钩子只做两件事：从事件里取「玩家 + 归一化值」→ self.fire(...)。

    fn player_destroyed_block(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerDestroyedBlockEvent,
    ) {
        // 事件没有玩家字段（`pos` / `state` / `block_entity`）：破坏方块的就是 acting player。
        let Some(p) = host.players().acting_player() else { return };
        let block = block_id_of(host, event.state);
        self.fire(host, p, Trig::Pick { block: &block, n: 1 });
    }

    fn entity_place(&self, host: &mut dyn ServerHost, event: &mut EntityPlaceEvent) -> Flow {
        // 字段：`placer: Option<EntityRef>`、`pos`、`state: BlockState`、`placed_against`、
        // `placement: Placement`。事件里没有玩家句柄：玩家放方块时 acting player 就是他，
        // 末影人 / 雪傀儡放的就不该记到玩家头上。
        if let Some(p) = host.players().acting_player() {
            let block = block_id_of(host, event.state);
            self.fire(host, p, Trig::Place { block: &block, n: 1 });
        }
        Flow::Continue
    }

    fn item_crafted(&self, host: &mut dyn ServerHost, event: &mut ItemCraftedEvent<'_>) {
        // 字段：`player: u128`、`recipe: &str`、`stack: &ItemStack`、`inputs: &[Option<ItemStack>]`
        let Some(p) = host.player(event.player) else { return };
        let (item, n) = stack_id_count(host, event.stack);
        self.fire(host, p, Trig::Craft { item: &item, n });
    }

    fn item_smelted(&self, host: &mut dyn ServerHost, event: &mut ItemSmeltedEvent<'_>) {
        // 字段：`player: u128`、`stack: Option<&ItemStack>`（空槽是 None）、`amount_removed: u32`
        let Some(p) = host.player(event.player) else { return };
        let Some(stack) = event.stack else { return };
        let (item, n) = stack_id_count(host, stack);
        let n = if n == 0 { event.amount_removed.max(1) } else { n };
        self.fire(host, p, Trig::Smelt { item: &item, n });
    }

    fn mob_killed(&self, host: &mut dyn ServerHost, event: &mut MobKilledEvent<'_>) {
        // 字段：`player: u128`、`entity: u32`、`kind: &str`
        let Some(p) = host.player(event.player) else { return };
        self.fire(host, p, Trig::Kill { entity: event.kind, n: 1 });
    }

    fn player_trade(&self, host: &mut dyn ServerHost, event: &mut PlayerTradeEvent<'_>) {
        // 字段：`player: u128`、`name: &str`、`entity_id: u32`（商人）
        let Some(p) = host.player(event.player) else { return };
        self.fire(host, p, Trig::Trade { n: 1 });
    }

    fn item_fished(&self, host: &mut dyn ServerHost, event: &mut ItemFishedEvent<'_>) -> Flow {
        // contract = collect 且 cancellable + `cancel: &mut bool` ⇒ 方法返回 `Flow`
        // （`dispatch.rs` 的 collect_cancel 分支）。字段：`player: u128`、`drops: Vec<ItemStack>` 等。
        if let Some(p) = host.player(event.player) {
            self.fire(host, p, Trig::Fish { n: 1 });
        }
        Flow::Continue
    }

    fn sleep_finished_time(
        &self,
        host: &mut dyn ServerHost,
        _event: &mut SleepFinishedTimeEvent<'_>,
    ) -> Flow {
        // contract = cancel ⇒ 返回 `Flow`。事件只有 `dimension` / `current` / `new_time` /
        // `adjustment`，没有玩家：谁真的睡够了看 `sleep_timer`（上限 110，100 = 睡够）。
        let players = host.players().server_players();
        for p in players {
            if p.sleep_timer(host).unwrap_or(0) >= 100 {
                self.fire(host, p, Trig::Sleep { n: 1 });
            }
        }
        Flow::Continue
    }

    fn player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerChangedDimensionEvent<'_>,
    ) {
        // 字段：`player: u128`、`name: &str`、`from: &str`、`to: &str`
        let Some(p) = host.player(event.player) else { return };
        self.fire(host, p, Trig::Dimension { to: event.to });
    }

    fn player_advancement_done(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerAdvancementDoneEvent<'_>,
    ) {
        // 字段：`player: u128`、`name: &str`、`advancement: &str`（就是进度 id）
        let Some(p) = host.player(event.player) else { return };
        if event.advancement.is_empty() {
            return;
        }
        self.fire(host, p, Trig::Advancement { id: event.advancement });
    }

    fn animal_tame(&self, host: &mut dyn ServerHost, event: &mut AnimalTameEvent<'_>) -> Flow {
        // contract = cancel ⇒ 返回 `Flow`；驯服者的字段名是 `tamer`（`u128`，不是 player）
        if let Some(p) = host.player(event.tamer) {
            self.fire(host, p, Trig::Tame { n: 1 });
        }
        Flow::Continue
    }

    fn player_enchant_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerEnchantItemEvent<'_>,
    ) {
        // 字段：`player: u128`、`player_entity_id: i32`、`item: &ItemStack`、`enchantments`
        let Some(p) = host.player(event.player) else { return };
        self.fire(host, p, Trig::Enchant { n: 1 });
    }

    fn brewing_complete(&self, host: &mut dyn ServerHost, _event: &mut BrewingCompleteEvent) {
        // 事件只有一个 `pos: [i32; 3]`（没有玩家）：把完成那一刻的活动玩家当作完成者
        if let Some(p) = host.players().acting_player() {
            self.fire(host, p, Trig::Brew { n: 1 });
        }
    }

    fn living_entity_use_item_finish(
        &self,
        host: HostSide<'_>,
        event: &mut LivingEntityUseItemFinishEvent<'_>,
    ) {
        // side = both ⇒ 钩子收到 `HostSide`（`host_param.rs`）；只有服务端算进度。
        // 字段：`stack: &ItemStack`、`entity: Option<i32>`、`hand: Hand`、`duration: i32`、`result`。
        let HostSide::Server(host) = host else { return };
        let Some(p) = host.players().acting_player() else { return };
        let (item, _n) = stack_id_count(host, event.stack);
        if item.is_empty() {
            return;
        }
        self.fire(host, p, Trig::Eat { item: &item, n: 1 });
    }
}

// ============================================================================
// 星图屏：建控件（客户端）
// ============================================================================

/// 客户端读一份服务器同步过来的进度副本。
///
/// `sync: true` 的附件在客户端有副本：`AttachmentType::get(host, holder)` 直接解码
/// （attachments.md：「a client keeps a copy for any holder it is asked about」）。
fn client_state(host: &mut dyn ClientHost) -> Option<PlayerState> {
    let p = host.local_player()?;
    STATE.get(host, holder_of(p)).ok()
}

/// 按当前章 + 当前进度重建控件。
///
/// 控件就是按钮 —— **按钮自带文字**（`Text::translate` 在客户端翻译），
/// 所以章节名 / 节点号 / 任务标题 / 步骤行都是真文字，
/// 不依赖还没确认过的「绘制文字」API。
fn rebuild_chart(u: &mut ChartUi, layout: &ui::ChartLayout, chapter: usize) {
    let mut widgets = Widgets::new();
    let mut acts: Vec<(WidgetId, Act)> = Vec::new();

    // ① 章节 chips
    for (i, ch) in pack_gen::CHAPTERS.iter().enumerate() {
        let Some(r) = layout.chips.get(i) else { continue };
        let label = Text::translate(&format!("starguide.chapter.{}", ch.id), vec![]);
        let id = widgets.add_button(Button::new([r.x, r.y, r.w, r.h], label));
        acts.push((id, Act::Chip(i)));
    }

    // ② 星座节点：编号小按钮（点一下选中，详情里看它是什么）
    for (i, (nx, ny)) in layout.node_pos.iter().enumerate() {
        let r = ui::node_rect((*nx, *ny), [34.0, 20.0], layout.canvas);
        let label = Text::literal((i + 1).to_string());
        let id = widgets.add_button(Button::new([r.x, r.y, r.w, r.h], label));
        acts.push((id, Act::Node(i)));
    }

    // ③ 详情：标题行 + 步骤行（只显示，不响应）
    let quests = chart::chapter_quests(chapter);
    let selected = u.selected.min(quests.len().saturating_sub(1));
    u.selected = selected;
    if let Some(qi) = quests.get(selected).copied() {
        let state = u
            .state
            .as_ref()
            .map(|st| chart::row_state(st, qi))
            .unwrap_or(chart::RowState::Locked);
        let mut lines: Vec<Text> = vec![detail_title(qi, selected, state)];
        if let Some(st) = &u.state {
            for s in chart::steps_of(st, qi) {
                lines.push(step_line(qi, &s));
            }
        }
        let buttons_top = layout.buttons.first().map(|b| b.y).unwrap_or(layout.detail.bottom());
        let rects = ui::detail_rows(layout.detail, buttons_top, lines.len(), 18.0);
        for (r, text) in rects.into_iter().zip(lines) {
            let id = widgets.add_button(Button::new([r.x, r.y, r.w, r.h], text));
            acts.push((id, Act::Info));
        }
    }

    // ④ 三个动作按钮：追踪 / 提示 / 关闭
    for (i, b) in layout.buttons.iter().enumerate() {
        let (key, act) = match i {
            0 => ("starguide.ui.track", Act::Track),
            1 => ("starguide.ui.hint", Act::Hint),
            _ => ("starguide.ui.close", Act::Close),
        };
        let id = widgets.add_button(Button::new(
            [b.x, b.y, b.w, b.h],
            Text::translate(key, vec![]),
        ));
        acts.push((id, act));
    }

    u.widgets = widgets;
    u.acts = acts;
}

/// 详情标题：`◆ ② 石制工具`（状态标记 + 节点号 + 任务名）。
fn detail_title(qi: u16, node: usize, state: chart::RowState) -> Text {
    let q = &pack_gen::QUESTS[qi as usize];
    let mark = match state {
        chart::RowState::Done => "starguide.ui.row.done",
        chart::RowState::Active => "starguide.ui.row.active",
        chart::RowState::Locked => "starguide.ui.row.locked",
    };
    let inner = Text::translate(
        "starguide.ui.node_title",
        vec![
            Text::literal((node + 1).to_string()),
            Text::translate(&format!("starguide.quest.{}.title", q.id), vec![]),
        ],
    );
    Text::translate(mark, vec![inner])
}

/// 详情里的一行步骤：`▸ 砍 8 根原木 (3/8)`。
fn step_line(qi: u16, s: &chart::StepRow) -> Text {
    let q = &pack_gen::QUESTS[qi as usize];
    let Some(def) = q.steps.get(s.idx as usize) else {
        return Text::literal("");
    };
    let name = Text::translate(&format!("starguide.step.{}.{}", q.id, def.id), vec![]);
    let key = if s.done {
        "starguide.ui.step_done"
    } else if s.optional {
        "starguide.ui.step_optional"
    } else {
        "starguide.ui.step_todo"
    };
    Text::translate(
        key,
        vec![
            name,
            Text::literal(s.cur.to_string()),
            Text::literal(s.need.to_string()),
        ],
    )
}

// ============================================================================
// 事件取值的薄封装：SDK 字段名变了只改这里
// ============================================================================

/// 能跳过的任务：**活跃的支线**（主线与星核不能跳）。
fn is_skippable(st: &PlayerState, qi: u16) -> bool {
    match pack_gen::QUESTS.get(qi as usize) {
        Some(q) => q.tier == quest::Tier::Side && !q.chapter_star && engine::is_active(st, qi),
        None => false,
    }
}

/// 命令来源的玩家（`CommandSource` 是 `#[non_exhaustive]`，必须带 `_` 兜底）。
fn source_player(event: &RunModCommandEvent<'_>) -> Option<PlayerRef> {
    match &event.source {
        CommandSource::Player { player, .. } => Some(player.clone()),
        _ => None,
    }
}

/// 读一个 `<name:word>` 参数。
///
/// `word` 与 greedy `text` 都落在 `CommandArgumentValue::String`（`command/mod.rs`）。
fn arg_word(event: &RunModCommandEvent<'_>, name: &str) -> Option<String> {
    match event.command.argument(name) {
        Some(CommandArgumentValue::String(s)) => Some(s.clone()),
        _ => None,
    }
}

/// 读一个 `<name:integer>` 参数（`CommandArgumentValue::Integer(i32)`）。
fn arg_int(event: &RunModCommandEvent<'_>, name: &str) -> Option<i32> {
    match event.command.argument(name) {
        Some(CommandArgumentValue::Integer(n)) => Some(*n),
        _ => None,
    }
}

/// 标签查询：先查我们自己的静态表，再交给 SDK 查原版标签。
///
/// `starguide:*`（food / iron_armor / wilds_biomes …）由 `tag_gen` 静态回答 ——
/// 那是我们自己的数据，不会陈旧，也不依赖 SDK 的标签 API。
/// 剩下 3 个原版标签走 SDK：
/// - 方块：`host.block_key(id)` → `host.block_in_tag(block, tag)`（`TagsHost`，返回 `Option<bool>`）
/// - 物品（`minecraft:beds` 那条 craft 目标）：`host.item_key(&Identifier)` +
///   `host.tags()` → `Tags::key(&Identifier)` → `Tags::is_in_tag(item, tag_key)`
fn tag_match(host: &dyn ServerHost, tag: &str, id: &str) -> bool {
    if let Some(hit) = tag_gen::matches(tag, id) {
        return hit;
    }
    if let Some(block) = host.block_key(id) {
        if host.block_in_tag(block, tag) == Some(true) {
            return true;
        }
    }
    item_in_tag(host, id, tag).unwrap_or(false)
}

/// 物品 id 在不在原版物品标签里（`Tags::is_in_tag`）。
fn item_in_tag(host: &dyn ServerHost, item: &str, tag: &str) -> Option<bool> {
    let item_id = Identifier::parse(item).ok()?;
    let tag_id = Identifier::parse(tag).ok()?;
    let key = host.item_key(&item_id)?;
    let tags = host.tags();
    let tag_key = tags.key(&tag_id)?;
    tags.is_in_tag(key, tag_key)
}

/// 玩家当前背包的非空槽 → `inv::Slot` 列表。
///
/// `player_inventory_slots(&self, player) -> Option<Vec<(u32, ItemStack)>>`（`host/players.rs`）：
/// 非空槽、槽号升序，0–35 主背包、36–39 护甲、40 副手、41 body、42 saddle。
fn snapshot_inv(host: &dyn ServerHost, player: PlayerRef) -> Option<Vec<inv::Slot>> {
    let slots = player.inventory_slots(host)?;
    let mut out = Vec::with_capacity(slots.len());
    for (_slot, stack) in slots {
        let (id, n) = stack_id_count(host, &stack);
        if n > 0 && !id.is_empty() {
            out.push(inv::Slot::new(&id, n));
        }
    }
    Some(out)
}

/// 物品堆 → (物品 id, 数量)。
///
/// `stack.item()` 是 `ItemKey`，`id(host)` 给注册名（wasm-hello 示例：`event.stack.item().id(host)`）；
/// 数量是 `stack.count()`。
fn stack_id_count(host: &dyn ServerHost, stack: &ItemStack) -> (String, u32) {
    (stack.item().id(host).to_string(), stack.count())
}

/// 方块状态 → 方块 id（`minecraft:oak_log`）。
///
/// 钩子事件里的 `BlockStateId` 在 API 这一侧已经换成拥有的 `BlockState`
/// （`dispatch.rs`：engine-inferred `BlockStateId` → `BlockState`），
/// 于是 `state.block()` 拿 `BlockKey`，`block.id(host)` 拿注册名。
fn block_id_of(host: &dyn ServerHost, state: BlockState) -> String {
    state.block().id(host).to_string()
}

/// 玩家位置（`[x, y, z]`）。
///
/// 三个位置类目标（`visit_biome` / `reach_y` / `distance_from_spawn`）靠它：
/// `player.entity()` 是 `EntityRef`，`entity_position` 在 `host/entities.rs` 里。
fn position_of(host: &dyn ServerHost, player: PlayerRef) -> Option<[f64; 3]> {
    player.entity().position(host)
}

/// 玩家离世界出生点的水平距离（格）。
///
/// `level_respawn_data(level) -> Option<RespawnData>`（`host/levels.rs`）；
/// `RespawnData { pos: [i32; 3], yaw, pitch }`（`world/types.rs`）。
/// 世界里只有一个出生点（Overworld），任何维度问都是同一个。
fn distance_from_spawn(host: &dyn ServerHost, player: PlayerRef) -> Option<u32> {
    let pos = position_of(host, player)?;
    let level = player.level(host)?;
    let spawn = level.respawn_data(host)?;
    let dx = pos[0] - f64::from(spawn.pos[0]);
    let dz = pos[2] - f64::from(spawn.pos[2]);
    Some((dx * dx + dz * dz).sqrt().floor() as u32)
}

/// 玩家当前群系 id（`minecraft:desert`）。
///
/// `player.level(host)` 给权威 `LevelRef`（server-services-and-players.md），
/// `level_biome_at(level, [x, y, z])` 在 `host/levels.rs` 里，返回 `Option<String>`。
fn biome_of(host: &dyn ServerHost, player: PlayerRef) -> Option<String> {
    let pos = position_of(host, player)?;
    let level = player.level(host)?;
    let at = [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ];
    level.biome_at(host, at)
}

// ============================================================================
// 还没接的钩子（每条都是「读事件 → Trig → self.fire」）
// ----------------------------------------------------------------------------
// 服务端：
//   player_bed_enter         -> 现在用 sleep_finished_time + sleep_timer >= 100 判「睡够」
//   player_xp_level_change   -> 现在没有 xp_level 目标
//   player_clone             -> 附件 copy_on_death 已处理数据；内存快照下次心跳自动重建
//   config_loading / config_reloading / config_unloading -> 服务端 TOML（progress_mode 等）
//   server_started           -> 外部任务包覆盖（horizon-mod-data/starguide/quests/*.json）
// 客户端：
//   screen_key_pressed_pre / screen_char_typed_pre -> 星图屏的键盘输入（widgets 支持，没接）
//   screen_closing           -> 保存选中章节
//   toast_add / item_tooltip -> 星图仪 tooltip 显示当前追踪
// 命令：
//   claim / mark / warp / reload
// 触发类目标（`Trig`）19 种里最后漏的 `distance_from_spawn` 也接上了（`distance_from_spawn()`）。
// 占位取值函数已全部接上 SDK（M1.9）：
//   block_id_of / position_of / biome_of / tag_match 的原版标签分支 / advancement_id_of（直接用 event.advancement）
// ============================================================================
