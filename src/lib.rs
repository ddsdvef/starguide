//! 星引 Starguide —— Starling / Sunrise 0.9.3 原生模组（.smod）
//!
//! 模块分工（除本文件外都是纯逻辑，都能 `cargo test`）：
//! `quest` 数据模型 / `state` 玩家进度 / `persist` 编解码 / `bounty` 委托 /
//! `engine` 触发与状态机 / `reward` 奖励 / `inv` 背包差分 / `focus` 现在看哪一步 /
//! `hints` 三级提示 / `ui` 星图与 HUD 布局 / `chart` 星图行 / `pack_gen`+`tag_gen` 静态表。
//!
//! 数据流只有一个入口（一次事件 = 一次附件读写）：
//! `钩子 → pump(host, player, &[Trig]) → engine → 奖励 → 提示 → state_set → 表现`。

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
use std::sync::{Mutex, OnceLock};

// 钩子事件类型 700+ 个，整包导入最省心。
use mod_api::*;

use engine::Trig;
use state::PlayerState;

/// 模组 id（= sunrise-mod.toml 的 id）。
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

fn get_bytes(c: &Compound, k: &str) -> Option<Vec<u8>> {
    match c.get(&k.into()) {
        Some(Tag::ByteArray(b)) => Some(b.clone()),
        _ => None,
    }
}

fn encode_state(st: &PlayerState, _cx: &CodecContext) -> Result<Option<Compound>, AttachmentError> {
    let b = persist::to_blob(st);
    Ok(Some(
        [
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
        .into(),
    ))
}

fn decode_state(c: &Compound, _cx: &CodecContext) -> Result<PlayerState, AttachmentError> {
    let mut b = persist::StateBlob::default();
    b.v = get_int(c, "v").ok_or(AttachmentError::Decode)?;
    b.ch = get_int(c, "ch").unwrap_or(0);
    b.done = get_bytes(c, "done").unwrap_or_default();
    b.boons = get_int(c, "boons").unwrap_or(0);
    b.dust = get_int(c, "dust").unwrap_or(0);
    b.trk = get_int(c, "trk").unwrap_or(-1);
    b.days = get_int(c, "days").unwrap_or(0);
    b.qn = get_int(c, "qn").unwrap_or(0);
    b.flags = get_int(c, "fl").unwrap_or(0);
    b.act = get_bytes(c, "act").unwrap_or_default();
    b.bty = get_bytes(c, "bty").unwrap_or_default();
    Ok(persist::from_blob(&b))
}

fn sync_encode(
    st: &PlayerState,
    cx: &CodecContext,
    _initial: bool,
) -> Result<Option<Compound>, AttachmentError> {
    encode_state(st, cx)
}

/// 每玩家的进度（`sync` ⇒ 客户端有一份副本，HUD / 星图直接读）。
static STATE_KEY: OnceLock<AttachmentKey<PlayerState>> = OnceLock::new();
/// 上一次看到的背包快照。**只存内存**：无 codec（不落盘）、不同步。
static INV_KEY: OnceLock<AttachmentKey<Vec<inv::Slot>>> = OnceLock::new();

fn state_get(host: &mut dyn Host, player: PlayerRef) -> Option<PlayerState> {
    STATE_KEY.get()?.get(host, holder_of(player), |v| v.clone()).ok()
}

fn state_set(host: &mut dyn Host, player: PlayerRef, st: PlayerState) {
    if let Some(k) = STATE_KEY.get() {
        let _ = k.set(host, holder_of(player), st);
    }
}

fn inv_get_existing(host: &mut dyn Host, player: PlayerRef) -> Option<Vec<inv::Slot>> {
    INV_KEY
        .get()?
        .get_existing(host, holder_of(player), |v| v.cloned())
        .ok()
        .flatten()
}

fn inv_set(host: &mut dyn Host, player: PlayerRef, v: Vec<inv::Slot>) {
    if let Some(k) = INV_KEY.get() {
        let _ = k.set(host, holder_of(player), v);
    }
}

fn inv_clear(host: &mut dyn Host, player: PlayerRef) {
    if let Some(k) = INV_KEY.get() {
        let _ = k.remove(host, holder_of(player));
    }
}

// ============================================================================
// 设置
// ============================================================================

static SET_HUD_SHOWN: OnceLock<SettingKey> = OnceLock::new();
static SET_HUD_COMPACT: OnceLock<SettingKey> = OnceLock::new();
static SET_SFX: OnceLock<SettingKey> = OnceLock::new();
static SET_HINTS: OnceLock<SettingKey> = OnceLock::new();
static SET_BIG_TEXT: OnceLock<SettingKey> = OnceLock::new();

fn setting_specs() -> [(SettingSpec, &'static OnceLock<SettingKey>); 5] {
    [
        (
            SettingSpec::toggle("hud_shown", "starguide.setting.hud_shown", true)
                .tooltip("starguide.setting.hud_shown.tooltip"),
            &SET_HUD_SHOWN,
        ),
        (
            SettingSpec::toggle("hud_compact", "starguide.setting.hud_compact", false)
                .tooltip("starguide.setting.hud_compact.tooltip"),
            &SET_HUD_COMPACT,
        ),
        (
            SettingSpec::toggle("sfx", "starguide.setting.sfx", true)
                .tooltip("starguide.setting.sfx.tooltip"),
            &SET_SFX,
        ),
        (
            SettingSpec::toggle("hints", "starguide.setting.hints", true)
                .tooltip("starguide.setting.hints.tooltip"),
            &SET_HINTS,
        ),
        (
            SettingSpec::toggle("big_text", "starguide.setting.big_text", false)
                .tooltip("starguide.setting.big_text.tooltip"),
            &SET_BIG_TEXT,
        ),
    ]
}

fn setting_bool_or(cell: &'static OnceLock<SettingKey>, host: &dyn ClientHost, default: bool) -> bool {
    match cell.get() {
        Some(k) => host.setting_bool(*k).unwrap_or(default),
        None => default,
    }
}

// ============================================================================
// 运行时状态（命令执行器是 'static 闭包，拿不到 &self，所以全放静态）
// ============================================================================

/// 服务端 tick 计数（= 1/20 秒一格）。
static CLOCK: AtomicU32 = AtomicU32::new(0);
/// 客户端：关屏请求（输入钩子只读 host）。
static CLOSE_SCREEN: AtomicBool = AtomicBool::new(false);
/// 客户端：待发命令（下一 tick 的 `client_tick_pre` 里发）。
static PENDING: Mutex<Option<String>> = Mutex::new(None);
/// 客户端星图屏状态。
static UI: OnceLock<Mutex<ChartUi>> = OnceLock::new();

fn ui() -> &'static Mutex<ChartUi> {
    UI.get_or_init(|| Mutex::new(ChartUi::default()))
}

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
    /// 只显示，不响应
    Info,
}

/// 星图屏的客户端状态。
struct ChartUi {
    /// 服务器同步过来的进度（`client_tick_pre` 刷新）
    state: Option<PlayerState>,
    chapter: usize,
    selected: usize,
    /// 上一次渲染时算出的可点矩形（鼠标命中用）
    hits: Vec<(ui::Rect, Act)>,
}

impl Default for ChartUi {
    fn default() -> Self {
        Self { state: None, chapter: 0, selected: 0, hits: Vec::new() }
    }
}

#[derive(Default)]
pub struct Starguide;

/// 一次 `pump` 里发生的委托事件。
#[derive(Default)]
struct BountyNews {
    done: Vec<u16>,
    expired: Vec<u16>,
}

/// HUD 要画的东西（客户端从同步进度里算出来）。
struct HudView {
    chapter: usize,
    title: Text,
    step: Text,
    cur: u32,
    need: u32,
    done: u32,
    total: u32,
}

/// 这次要发给玩家的一条提示。
struct Hint {
    key: String,
    level: u8,
}

/// 玩家 → 附件持有者。
fn holder_of(player: PlayerRef) -> Holder {
    Holder::Player(player.uuid())
}

impl Starguide {
    fn now() -> u32 {
        CLOCK.load(Ordering::Relaxed)
    }

    /// 一次事件的总入口：**读一次状态、写一次状态**。
    fn pump(host: &mut dyn ServerHost, player: PlayerRef, trigs: &[Trig<'_>]) -> engine::Progress {
        let Some(mut st) = state_get(host, player) else {
            return engine::Progress::new();
        };
        let before = st.clone();
        let now = Self::now();

        let mut p = engine::Progress::new();
        let mut news = BountyNews::default();
        {
            let h: &dyn ServerHost = &*host;
            for t in trigs {
                let d = engine::apply_trigger(&mut st, t, &|tag, id| tag_match(h, tag, id), now);
                p.merge(d);
                news.done
                    .extend(bounty::advance(&mut st.bounties, t, &|tag, id| tag_match(h, tag, id)));
            }
        }
        if trigs.is_empty() {
            p.merge(engine::settle(&mut st, now));
            news.expired.extend(bounty::expire(&mut st.bounties, 20));
        }

        let mut actions = Self::grant_rewards(&mut st, &p);
        for bi in &news.done {
            if let Some(b) = pack_gen::BOUNTIES.get(*bi as usize) {
                let (dust, xp) = bounty::reward(b, (now as u64) ^ ((*bi as u64) << 8));
                st.dust = st.dust.saturating_add(dust as i32);
                if xp > 0 {
                    actions.push(reward::Action::Xp(xp));
                }
            }
        }
        let hint = Self::tick_hint(&mut st, now);

        if st == before {
            return p;
        }
        state_set(host, player, st);
        Self::celebrate(host, player, &p, &actions, &news);
        Self::show_hint(host, player, hint);
        p
    }

    fn fire(host: &mut dyn ServerHost, player: PlayerRef, trig: Trig<'_>) {
        let _ = Self::pump(host, player, &[trig]);
    }

    fn grant_rewards(st: &mut PlayerState, p: &engine::Progress) -> Vec<reward::Action> {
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
    fn tick_hint(st: &mut PlayerState, now: u32) -> Option<Hint> {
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
                continue;
            }
            let key = hints::key(q.id, &q.steps[si].id, level);
            return Some(Hint { key, level });
        }
        None
    }

    fn show_hint(host: &mut dyn ServerHost, player: PlayerRef, hint: Option<Hint>) {
        let Some(h) = hint else { return };
        let text = Text::translate("starguide.msg.hint", vec![Text::translate(&h.key, vec![])]);
        if h.level >= 3 {
            let _ = player.tell(host, text);
            Self::run_as(
                host,
                player,
                "/playsound minecraft:entity.experience_orb.pickup player @s ~ ~ ~ 0.6 1.2",
            );
        } else {
            let _ = player.action_bar(host, text);
        }
    }

    /// 表现层：全部走原版命令 + 原版文本组件。
    fn celebrate(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        p: &engine::Progress,
        actions: &[reward::Action],
        news: &BountyNews,
    ) {
        for cmd in reward::commands(actions) {
            Self::run_as(host, player, &cmd);
        }
        for (quest, step) in &p.steps_done {
            let Some(q) = pack_gen::QUESTS.get(*quest as usize) else { continue };
            let Some(s) = q.steps.get(*step as usize) else { continue };
            let text = Text::translate(
                "starguide.msg.step_done",
                vec![Text::translate(&format!("starguide.step.{}.{}", q.id, s.id), vec![])],
            );
            let _ = player.action_bar(host, text);
        }
        for quest in &p.quests_done {
            let Some(q) = pack_gen::QUESTS.get(*quest as usize) else { continue };
            let text = Text::translate(
                "starguide.msg.quest_done",
                vec![Text::translate(&format!("starguide.quest.{}.title", q.id), vec![])],
            );
            let _ = player.action_bar(host, text);
            Self::run_as(
                host,
                player,
                "/playsound minecraft:entity.player.levelup player @s ~ ~ ~ 1 1.4",
            );
        }
        for ci in &p.chapters_lit {
            let Some(ch) = pack_gen::CHAPTERS.get(*ci as usize) else { continue };
            let name = Text::translate(&format!("starguide.chapter.{}", ch.id), vec![]);
            let _ = host
                .messages()
                .broadcast(Text::translate("starguide.msg.chapter_lit", vec![name]));
            Self::run_console(host, "execute at @a run summon minecraft:firework_rocket ~ ~2 ~");
        }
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

    /// 以玩家身份执行一条命令：`@s` / `~` 都是他。
    fn run_as(host: &mut dyn ServerHost, player: PlayerRef, cmd: &str) {
        let _ = player.entity().run_command_with_output(
            host,
            cmd,
            PermissionLevel::Gamemasters,
            true,
        );
    }

    /// 控制台身份执行。
    fn run_console(host: &mut dyn ServerHost, cmd: &str) {
        let _ = host.commands().run_command(cmd);
    }

    /// 背包差分 → `have`（当前总数）+ `gained`（正增量）。
    fn poll_inventory(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        have: &mut Vec<(String, u32)>,
        gained: &mut Vec<(String, u32)>,
    ) {
        let Some(cur) = snapshot_inv(host, player) else { return };
        let prev = inv_get_existing(host, player);
        let d = inv::diff(prev.as_deref(), &cur);
        *have = d.have;
        *gained = d.gained;
        if prev.as_deref() != Some(cur.as_slice()) {
            inv_set(host, player, cur);
        }
    }

    /// 从客户端缓存的同步进度算出 HUD 要画的东西。
    fn hud_view() -> Option<HudView> {
        let u = ui().lock().ok()?;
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

    fn hud_idle_key() -> &'static str {
        let all = ui()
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

    fn queue_cmd(cmd: impl Into<String>) {
        if let Ok(mut p) = PENDING.lock() {
            *p = Some(cmd.into());
        }
    }

    /// 星图屏上点了一下（在 `screen_mouse_button_pressed_pre` 里调）。
    fn screen_click(x: f32, y: f32) {
        let Ok(mut guard) = ui().lock() else { return };
        let u = &mut *guard;
        let mut act = None;
        for (r, a) in &u.hits {
            if r.contains(x, y) {
                act = Some(*a);
                break;
            }
        }
        match act {
            Some(Act::Chip(i)) => {
                u.chapter = i;
                u.selected = 0;
            }
            Some(Act::Node(i)) => {
                u.selected = i;
            }
            Some(Act::Track) => {
                if let Some(qi) = chart::chapter_quests(u.chapter).get(u.selected) {
                    let q = &pack_gen::QUESTS[*qi as usize];
                    Self::queue_cmd(format!("/starguide track {}", q.id));
                }
            }
            Some(Act::Hint) => {
                Self::queue_cmd("/starguide hint".to_string());
            }
            Some(Act::Close) => {
                CLOSE_SCREEN.store(true, Ordering::Relaxed);
            }
            Some(Act::Info) | None => {}
        }
    }
}

// ============================================================================
// 物品行为
// ============================================================================

/// `starguide:chart`：右键打开星图屏。
struct ChartPart;

#[mod_api::sunrise_part]
impl ItemPart for ChartPart {
    fn use_item(&self, host: HostSide<'_>, _event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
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

#[mod_api::sunrise_part]
impl ItemPart for HintScrollPart {
    fn use_item(&self, host: HostSide<'_>, _event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        if let HostSide::Server(host) = host {
            use_and_consume(host, "/starguide hint", "starguide:hint_scroll");
        }
        None
    }
}

/// `starguide:skip_scroll`：右键跳过一条支线，卷轴消耗 1。
struct SkipScrollPart;

#[mod_api::sunrise_part]
impl ItemPart for SkipScrollPart {
    fn use_item(&self, host: HostSide<'_>, _event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        if let HostSide::Server(host) = host {
            use_and_consume(host, "/starguide skip", "starguide:skip_scroll");
        }
        None
    }
}

/// 服务端：以玩家身份跑一条命令，然后从背包扣掉 1 个物品。
fn use_and_consume(host: &mut dyn ServerHost, cmd: &str, item: &str) {
    let Some(p) = host.players().acting_player() else { return };
    let _ = p
        .entity()
        .run_command_with_output(host, cmd, PermissionLevel::Gamemasters, true);
    let clear = format!("/clear @s {item} 1");
    let _ = p
        .entity()
        .run_command_with_output(host, &clear, PermissionLevel::Gamemasters, true);
}

// ============================================================================
// Hooks
// ============================================================================

#[mod_api::sunrise_mod]
impl Hooks for Starguide {
    // ------------------------------ 注册 ------------------------------
    /// 声明模组自己的物品（Sunrise 原生模组在代码里声明，模型/贴图放 assets/）。
    /// `item_key` 只是引用已存在的物品，必须先在这里（或 data/<id>/sunrise/item/）声明。
    fn items(&self, _cx: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        let mut chart = Item::new("starguide:chart", "minecraft:paper");
        chart.max_stack_size = Some(1);
        chart.rarity = Some(Rarity::Rare);
        let _ = event.register(chart);

        let mut hint_scroll = Item::new("starguide:hint_scroll", "minecraft:paper");
        hint_scroll.max_stack_size = Some(16);
        hint_scroll.rarity = Some(Rarity::Common);
        let _ = event.register(hint_scroll);

        let mut skip_scroll = Item::new("starguide:skip_scroll", "minecraft:paper");
        skip_scroll.max_stack_size = Some(16);
        skip_scroll.rarity = Some(Rarity::Rare);
        let _ = event.register(skip_scroll);

        let mut star_dust = Item::new("starguide:star_dust", "minecraft:glowstone_dust");
        star_dust.rarity = Some(Rarity::Uncommon);
        let _ = event.register(star_dust);
    }

    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let _ = r.register_custom_stat("quests_done");
        for (spec, slot) in setting_specs() {
            if let Ok(k) = r.register_setting(spec) {
                let _ = slot.set(k);
            }
        }
        if let Ok(k) = r.register_attachment_type(
            AttachmentDescriptor::new("starguide:state", PlayerState::default)
                .serialize(AttachmentCodec { encode: encode_state, decode: decode_state })
                .sync(AttachmentSyncCodec { encode: sync_encode, decode: decode_state })
                .copy_on_death(),
        ) {
            let _ = STATE_KEY.set(k);
        }
        if let Ok(k) = r
            .register_attachment_type(AttachmentDescriptor::new("starguide:inv", Vec::<inv::Slot>::new))
        {
            let _ = INV_KEY.set(k);
        }
        let chart = r.item_key("starguide:chart");
        let _ = r.item_part(chart, ChartPart);
        let hint_scroll = r.item_key("starguide:hint_scroll");
        let _ = r.item_part(hint_scroll, HintScrollPart);
        let skip_scroll = r.item_key("starguide:skip_scroll");
        let _ = r.item_part(skip_scroll, SkipScrollPart);
    }

    // ------------------------------ 命令 ------------------------------
    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(Command::new("starguide progress").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide hint").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(
            Command::new("starguide track <quest:word>").executes(|h, _, inv| run_cmd(h, inv)),
        );
        event.commands.push(Command::new("starguide untrack").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide bounty").executes(|h, _, inv| run_cmd(h, inv)));
        event
            .commands
            .push(Command::new("starguide bounty take").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(
            Command::new("starguide bounty drop <slot:integer>").executes(|h, _, inv| run_cmd(h, inv)),
        );
        event.commands.push(Command::new("starguide skip").executes(|h, _, inv| run_cmd(h, inv)));
    }

    fn register_client_commands(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut RegisterClientCommandsEvent<'_>,
    ) {
        event.commands.push(Command::new("xg").executes_client(|host, _inv| {
            if host.mod_screen() != Some(SCREEN) {
                host.mod_screen_open(SCREEN);
            }
            Some(1)
        }));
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
        if CLOSE_SCREEN.swap(false, Ordering::Relaxed) && host.mod_screen() == Some(SCREEN) {
            host.mod_screen_close(SCREEN);
        }
        let cmd = PENDING.lock().ok().and_then(|mut p| p.take());
        if let Some(cmd) = cmd {
            if host.playing() {
                let _ = host.send_chat(&cmd);
            }
        }
        if host.playing() {
            if let Some(st) = client_state(host) {
                if let Ok(mut u) = ui().lock() {
                    if u.state.as_ref() != Some(&st) {
                        u.state = Some(st);
                    }
                }
            }
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if host.mod_screen() != Some(SCREEN) {
            return;
        }
        Self::draw_chart(host, &mut *event.draw, event.screen.mouse);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(SCREEN) {
            return Flow::Continue;
        }
        let m = event.screen.mouse;
        Self::screen_click(m[0], m[1]);
        Flow::Cancel
    }

    /// HUD 追踪层：底板 + 真文字 + 两条进度条。
    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if !host.playing() || !setting_bool_or(&SET_HUD_SHOWN, host, true) {
            return;
        }
        let compact = setting_bool_or(&SET_HUD_COMPACT, host, false);
        let draw = &mut *event.draw;

        let Some(v) = Self::hud_view() else {
            let line = Text::translate(Self::hud_idle_key(), vec![]);
            let s = host.text_string(&line);
            let w = draw.text_width(&s).clamp(48.0, 240.0) + 12.0;
            draw.fill([4.0, 4.0, w, 16.0], 0x8800_0000);
            draw.text(&s, [8.0, 7.0], 0xFFB0_B8C8, false);
            return;
        };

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
        let first = host.text_string(&first);
        let second = second.map(|t| host.text_string(&t));

        let w1 = draw.text_width(&first).clamp(48.0, 240.0);
        let w2 = second.as_deref().map(|s| draw.text_width(s)).unwrap_or(0.0);
        let w = (w1.max(w2) + 14.0).max(72.0);
        let h = if compact { 16.0 } else { 38.0 };
        let r = ui::Rect::new(4.0, 4.0, w, h);

        draw.fill_gradient([r.x, r.y, r.w, r.h], 0xB410_1420, 0x9008_0C14);
        draw.text(&first, [r.x + 4.0, r.y + 3.0], 0xFFFF_FFFF, true);
        if let Some(second) = &second {
            draw.text(second, [r.x + 4.0, r.y + 15.0], 0xFFCF_E8FF, false);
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
        let Some(player) = host.player(event.player) else {
            return;
        };
        let _ = Self::pump(host, player, &[]);
        if let Some(mut st) = state_get(host, player) {
            if !st.flag(state::FLAG_CHART) {
                st.set_flag(state::FLAG_CHART);
                state_set(host, player, st);
                Self::run_as(host, player, &format!("/give @s {} 1", CHART_ITEM));
                let _ = player.tell(host, Text::translate("starguide.msg.welcome", vec![]));
            }
        }
        inv_clear(host, player);
    }

    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if !matches!(event.phase, ServerTickPhase::ServerTickEnd { .. }) {
            return;
        }
        let tick = CLOCK.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        if tick % 20 != 0 {
            return;
        }
        let day = tick % hints::DAY == 0;
        let players = host.players().server_players();
        for p in players {
            let mut have: Vec<(String, u32)> = Vec::new();
            let mut gained: Vec<(String, u32)> = Vec::new();
            Self::poll_inventory(host, p, &mut have, &mut gained);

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
            let _ = Self::pump(host, p, &trigs);
        }
    }

    fn player_logged_out(&self, _host: &mut dyn ServerHost, _event: &mut PlayerLoggedOutEvent<'_>) {}

    // ------------------------------ 服务端：触发钩子 ------------------------------
    fn player_destroyed_block(&self, host: HostSide<'_>, event: &mut PlayerDestroyedBlockEvent) {
        let HostSide::Server(host) = host else { return };
        let Some(p) = host.players().acting_player() else { return };
        let block = block_id_of(host, event.state);
        Self::fire(host, p, Trig::Pick { block: &block, n: 1 });
    }

    fn entity_place(&self, host: &mut dyn ServerHost, event: &mut EntityPlaceEvent) -> Flow {
        if let Some(p) = host.players().acting_player() {
            let block = block_id_of(host, event.state);
            Self::fire(host, p, Trig::Place { block: &block, n: 1 });
        }
        Flow::Continue
    }

    fn item_crafted(&self, host: &mut dyn ServerHost, event: &mut ItemCraftedEvent<'_>) {
        let Some(p) = host.player(event.player) else { return };
        let (item, n) = stack_id_count(host, event.stack);
        Self::fire(host, p, Trig::Craft { item: &item, n });
    }

    fn item_smelted(&self, host: HostSide<'_>, event: &mut ItemSmeltedEvent<'_>) {
        let HostSide::Server(host) = host else { return };
        let p = event.player;
        let (item, n) = view_id_count(host, &event.stack);
        let n = if n == 0 { event.amount_removed.max(1) } else { n };
        Self::fire(host, p, Trig::Smelt { item: &item, n });
    }

    /// `living_death` 取代旧 `mob_killed`（事件里没有玩家字段，取当前 acting player）。
    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        if let Some(p) = host.players().acting_player() {
            Self::fire(host, p, Trig::Kill { entity: event.kind, n: 1 });
        }
        Flow::Continue
    }

    fn trade_with_villager(&self, host: &mut dyn ServerHost, _event: &mut TradeWithVillagerEvent<'_>) {
        if let Some(p) = host.players().acting_player() {
            Self::fire(host, p, Trig::Trade { n: 1 });
        }
    }

    fn item_fished(&self, host: &mut dyn ServerHost, event: &mut ItemFishedEvent<'_, '_>) -> Flow {
        if let Some(p) = host.player(event.player) {
            Self::fire(host, p, Trig::Fish { n: 1 });
        }
        Flow::Continue
    }

    fn sleep_finished_time(
        &self,
        host: &mut dyn ServerHost,
        _event: &mut SleepFinishedTimeEvent<'_>,
    ) -> Flow {
        let players = host.players().server_players();
        for p in players {
            if p.sleep_timer(host).unwrap_or(0) >= 100 {
                Self::fire(host, p, Trig::Sleep { n: 1 });
            }
        }
        Flow::Continue
    }

    fn player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerChangedDimensionEvent<'_>,
    ) {
        let Some(p) = host.player(event.player) else { return };
        Self::fire(host, p, Trig::Dimension { to: event.to });
    }

    fn player_advancement_done(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerAdvancementDoneEvent<'_>,
    ) {
        let Some(p) = host.player(event.player) else { return };
        if event.advancement.is_empty() {
            return;
        }
        Self::fire(host, p, Trig::Advancement { id: event.advancement });
    }

    fn animal_tame(&self, host: &mut dyn ServerHost, event: &mut AnimalTameEvent<'_>) -> Flow {
        if let Some(p) = host.player(event.tamer) {
            Self::fire(host, p, Trig::Tame { n: 1 });
        }
        Flow::Continue
    }

    fn player_enchant_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerEnchantItemEvent<'_>,
    ) {
        let Some(p) = host.player(event.player) else { return };
        Self::fire(host, p, Trig::Enchant { n: 1 });
    }

    fn potion_brew_post(&self, host: &mut dyn ServerHost, _event: &mut PotionBrewPostEvent<'_, '_>) {
        if let Some(p) = host.players().acting_player() {
            Self::fire(host, p, Trig::Brew { n: 1 });
        }
    }

    fn living_entity_use_item_finish(
        &self,
        host: HostSide<'_>,
        event: &mut LivingEntityUseItemFinishEvent<'_>,
    ) {
        let HostSide::Server(host) = host else { return };
        let Some(p) = host.players().acting_player() else { return };
        let (item, _n) = stack_id_count(host, event.stack);
        if item.is_empty() {
            return;
        }
        Self::fire(host, p, Trig::Eat { item: &item, n: 1 });
    }
}

// ============================================================================
// 星图屏：画 (客户端)
// ============================================================================

impl Starguide {
    fn draw_chart(host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        let [w, h] = draw.size();
        let Ok(mut guard) = ui().lock() else { return };
        let u = &mut *guard;
        let chapter = u.chapter.min(pack_gen::CHAPTERS.len().saturating_sub(1));
        u.chapter = chapter;
        let nodes: &[[f32; 2]] = pack_gen::CHAPTERS.get(chapter).map(|c| c.nodes).unwrap_or(&[]);
        let layout = ui::star_chart([w, h], pack_gen::CHAPTERS.len(), nodes);
        let mut hits: Vec<(ui::Rect, Act)> = Vec::new();

        // ① 底 + 三块面板
        draw.fill([0.0, 0.0, w, h], 0xE6_0B10_1E);
        draw.fill(
            [layout.top_bar.x, layout.top_bar.y, layout.top_bar.w, layout.top_bar.h],
            0x33_FFFFFF,
        );
        draw.fill(
            [layout.canvas.x, layout.canvas.y, layout.canvas.w, layout.canvas.h],
            0x14_FFFFFF,
        );
        draw.fill(
            [layout.detail.x, layout.detail.y, layout.detail.w, layout.detail.h],
            0x28_FFFFFF,
        );

        // ② 星座：点线 + 节点亮点
        let edges = pack_gen::CHAPTERS.get(chapter).map(|c| c.edges).unwrap_or(&[]);
        for e in edges {
            let (Some(a), Some(b)) = (
                layout.node_pos.get(e[0] as usize),
                layout.node_pos.get(e[1] as usize),
            ) else {
                continue;
            };
            for (dx, dy) in ui::edge_dots(*a, *b, 18) {
                draw.fill([dx - 1.0, dy - 1.0, 2.0, 2.0], 0x66_9AD8_FF);
            }
        }
        for (nx, ny) in &layout.node_pos {
            draw.fill([*nx - 2.0, *ny - 2.0, 4.0, 4.0], 0xCC_CFE8_FF);
        }

        // ③ 章节简介（带裁剪）
        if let Some(ch) = pack_gen::CHAPTERS.get(chapter) {
            let blurb = host
                .text_string(&Text::translate(&format!("starguide.chapter.{}.blurb", ch.id), vec![]));
            let rect = [layout.canvas.x, layout.canvas.y, layout.canvas.w, 14.0];
            let _ = draw.with_scissor(rect, &mut |d| {
                d.text(&blurb, [layout.canvas.x + 6.0, layout.canvas.y + 4.0], 0xFFB0_C4DC, false);
            });
        }

        // ④ 章节 chips
        for (i, ch) in pack_gen::CHAPTERS.iter().enumerate() {
            let Some(r) = layout.chips.get(i).copied() else { continue };
            let hover = r.contains(mouse[0], mouse[1]);
            let bg = if i == chapter {
                0x66_7F6BFF
            } else if hover {
                0x44_FFFFFF
            } else {
                0x22_FFFFFF
            };
            draw.fill([r.x, r.y, r.w, r.h], bg);
            let label = host.text_string(&Text::translate(&format!("starguide.chapter.{}", ch.id), vec![]));
            draw.text(&label, [r.x + 3.0, r.y + 3.0], 0xFFFF_FFFF, false);
            hits.push((r, Act::Chip(i)));
        }

        // ⑤ 节点按钮（点一下选中）
        for (i, (nx, ny)) in layout.node_pos.iter().enumerate() {
            let r = ui::node_rect((*nx, *ny), [34.0, 20.0], layout.canvas);
            let selected = i == u.selected;
            let hover = r.contains(mouse[0], mouse[1]);
            if selected {
                draw.fill([r.x, r.y, r.w, r.h], 0x55_FFD4_66);
            } else if hover {
                draw.fill([r.x, r.y, r.w, r.h], 0x33_FFFFFF);
            }
            let label = (i + 1).to_string();
            draw.text(&label, [r.x + 12.0, r.y + 6.0], 0xFFFF_FFFF, false);
            hits.push((r, Act::Node(i)));
        }

        // ⑥ 详情：标题行 + 步骤行（只显示）
        let quests = chart::chapter_quests(chapter);
        let selected = u.selected.min(quests.len().saturating_sub(1));
        u.selected = selected;
        let mut lines: Vec<Text> = Vec::new();
        if let Some(qi) = quests.get(selected).copied() {
            let st = u
                .state
                .as_ref()
                .map(|s| chart::row_state(s, qi))
                .unwrap_or(chart::RowState::Locked);
            lines.push(detail_title(qi, selected, st));
            if let Some(s) = &u.state {
                for row in chart::steps_of(s, qi) {
                    lines.push(step_line(qi, &row));
                }
            }
        }
        let buttons_top = layout.buttons.first().map(|b| b.y).unwrap_or(layout.detail.bottom());
        let rects = ui::detail_rows(layout.detail, buttons_top, lines.len(), 18.0);
        for (r, text) in rects.into_iter().zip(lines) {
            let s = host.text_string(&text);
            draw.text(&s, [r.x + 2.0, r.y + 3.0], 0xFFE6_EEFF, false);
        }

        // ⑦ 三个动作按钮：追踪 / 提示 / 关闭
        for (i, b) in layout.buttons.iter().enumerate() {
            let (key, act) = match i {
                0 => ("starguide.ui.track", Act::Track),
                1 => ("starguide.ui.hint", Act::Hint),
                _ => ("starguide.ui.close", Act::Close),
            };
            let hover = b.contains(mouse[0], mouse[1]);
            draw.fill([b.x, b.y, b.w, b.h], if hover { 0x55_7F6BFF } else { 0x33_FFFFFF });
            let label = host.text_string(&Text::translate(key, vec![]));
            draw.text(&label, [b.x + 4.0, b.y + 4.0], 0xFFFF_FFFF, false);
            hits.push((*b, act));
        }

        u.hits = hits;
    }
}

/// 客户端读一份服务器同步过来的进度副本。
fn client_state(host: &mut dyn ClientHost) -> Option<PlayerState> {
    let p = host.local_player()?;
    STATE_KEY.get()?.get(host, holder_of(p), |v| v.clone()).ok()
}

/// 详情标题：`◆ ② 石制工具`。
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
// 事件取值的薄封装
// ============================================================================

/// 能跳过的任务：活跃的支线。
fn is_skippable(st: &PlayerState, qi: u16) -> bool {
    match pack_gen::QUESTS.get(qi as usize) {
        Some(q) => q.tier == quest::Tier::Side && !q.chapter_star && engine::is_active(st, qi),
        None => false,
    }
}

/// 读一个 `<name:word>` 参数。
fn arg_word(inv: &CommandInvocation, name: &str) -> Option<String> {
    match inv.argument(name) {
        Some(CommandArgumentValue::String(s)) => Some(s.clone()),
        _ => None,
    }
}

/// 读一个 `<name:integer>` 参数。
fn arg_int(inv: &CommandInvocation, name: &str) -> Option<i32> {
    match inv.argument(name) {
        Some(CommandArgumentValue::Integer(n)) => Some(*n),
        _ => None,
    }
}

/// 标签查询：先查自己的静态表，再交给 SDK 查原版标签。
fn tag_match(host: &dyn ServerHost, tag: &str, id: &str) -> bool {
    if let Some(hit) = tag_gen::matches(tag, id) {
        return hit;
    }
    let Ok(tag_id) = Identifier::parse(tag) else { return false };
    let tags = host.tags();
    let Some(tag_key) = tags.key(&tag_id) else { return false };
    if let Some(block) = host.block_key(id) {
        if tags.block_in_tag(block, tag_key.typed::<BlockKey>()) == Some(true) {
            return true;
        }
    }
    if let Ok(item_id) = Identifier::parse(id) {
        if let Some(item) = host.item_key(&item_id) {
            if tags.is_in_tag(item, tag_key.typed::<ItemKey>()) == Some(true) {
                return true;
            }
        }
    }
    false
}

/// 玩家当前背包的非空槽 → `inv::Slot` 列表。
fn snapshot_inv(host: &dyn ServerHost, player: PlayerRef) -> Option<Vec<inv::Slot>> {
    player.with_inventory(host, |view| {
        let mut out: Vec<inv::Slot> = Vec::new();
        for (_slot, stack) in view.iter() {
            let id = item_id_of(host, stack.item());
            let n = stack.count();
            if n > 0 && !id.is_empty() {
                out.push(inv::Slot::new(&id, n));
            }
        }
        out
    })
}

fn item_id_of(host: &dyn ServerHost, item: ItemKey) -> String {
    item.id(host).unwrap_or("").to_string()
}

/// 物品堆 → (物品 id, 数量)。
fn stack_id_count(host: &dyn ServerHost, stack: &ItemStack) -> (String, u32) {
    (item_id_of(host, stack.item()), stack.count())
}

/// 物品视图 → (物品 id, 数量)。
fn view_id_count(host: &dyn ServerHost, stack: &ItemStackView<'_>) -> (String, u32) {
    (item_id_of(host, stack.item()), stack.count())
}

/// 方块状态 → 方块 id。
fn block_id_of(host: &dyn ServerHost, state: BlockState) -> String {
    state.block().id(host).unwrap_or("").to_string()
}

/// 玩家位置。
fn position_of(host: &dyn ServerHost, player: PlayerRef) -> Option<[f64; 3]> {
    player.entity().position(host)
}

/// 玩家离世界出生点的水平距离（格）。
fn distance_from_spawn(host: &dyn ServerHost, player: PlayerRef) -> Option<u32> {
    let pos = position_of(host, player)?;
    let level = player.level(host)?;
    let spawn = level.respawn_data(host)?.position.pos();
    let dx = pos[0] - f64::from(spawn.x);
    let dz = pos[2] - f64::from(spawn.z);
    Some((dx * dx + dz * dz).sqrt().floor() as u32)
}

/// 玩家当前群系 id。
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
// /starguide … 子命令（服务端执行器）
// ============================================================================

fn run_cmd(host: &mut dyn ServerHost, inv: &CommandInvocation) -> Result<i32, Box<Text>> {
    let Some(player) = inv.player() else {
        let _ = host
            .commands()
            .feedback(Text::literal("starguide: 这条命令只能由玩家执行"), false);
        return Ok(0);
    };
    let Some(mut st) = state_get(host, player) else {
        return Ok(0);
    };
    let sub = inv.literals.get(1).map(String::as_str).unwrap_or("");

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
            let want = arg_word(inv, "quest").unwrap_or_default();
            match engine::quest_index(&want) {
                None => {
                    let text = Text::translate("starguide.msg.not_found", vec![Text::literal(want)]);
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
                        state_set(host, player, st);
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
            state_set(host, player, st);
        }
        "bounty" => match inv.literals.get(2).map(String::as_str) {
            Some("take") => {
                let seed = Starguide::now() as u64;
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
                                state_set(host, player, st);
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
                let n = arg_int(inv, "slot").unwrap_or(0);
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
                    state_set(host, player, st);
                    let _ = player.tell(
                        host,
                        Text::translate("starguide.msg.bounty_dropped", vec![title]),
                    );
                }
            }
            _ => {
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
                        state_set(host, player, st);
                        let title = Text::translate(&format!("starguide.quest.{}.title", q.id), vec![]);
                        let _ = player.tell(host, Text::translate("starguide.msg.skipped", vec![title]));
                        let _ = Starguide::pump(host, player, &[]);
                    }
                }
            }
        }
        _ => {}
    }
    Ok(0)
}
