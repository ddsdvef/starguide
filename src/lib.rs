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

mod boons;
mod bounty;
mod chart;
mod compendium;
mod compendium_gen;
mod describe;
mod engine;
mod focus;
mod hints;
mod inv;
mod pack_gen;
mod persist;
mod quest;
mod reward;
mod screen;
mod shop;
mod state;
mod tag_gen;
mod ui;
mod ui_theme;

use std::collections::{HashMap, VecDeque};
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
            ("cmp".into(), Tag::ByteArray(b.cmp)),
            ("mrk".into(), Tag::ByteArray(b.mrk)),
            ("wcd".into(), Tag::Int(b.wcd)),
            ("hth".into(), Tag::Int(b.hth)),
            ("gld".into(), Tag::Int(b.gld)),
            ("rday".into(), Tag::Int(b.rday)),
            ("bed".into(), Tag::ByteArray(b.bed)),
            ("dday".into(), Tag::Int(b.dday)),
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
    b.cmp = get_bytes(c, "cmp").unwrap_or_default();
    b.mrk = get_bytes(c, "mrk").unwrap_or_default();
    b.wcd = get_int(c, "wcd").unwrap_or(0);
    b.hth = get_int(c, "hth").unwrap_or(0);
    b.gld = get_int(c, "gld").unwrap_or(0);
    b.rday = get_int(c, "rday").unwrap_or(-1);
    b.bed = get_bytes(c, "bed").unwrap_or_default();
    b.dday = get_int(c, "dday").unwrap_or(-1);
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

/// 客户端读服务器同步过来的本地玩家进度副本。
fn client_state(host: &mut dyn ClientHost) -> Option<PlayerState> {
    let p = host.local_player()?;
    let k = STATE_KEY.get()?;
    k.get(host, holder_of(p), |v| v.clone()).ok()
}

/// 由网络实体 id 找到真实在线玩家（不回落到「当前操作玩家」，防止多人服串号）。
fn player_by_entity(host: &mut dyn ServerHost, entity_id: u32) -> Option<PlayerRef> {
    let e = host.entity(entity_id)?;
    let uuid = e.uuid(host)?;
    host.player(uuid)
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
static SET_HUD_SCALE: OnceLock<SettingKey> = OnceLock::new();
static SET_HUD_CORNER: OnceLock<SettingKey> = OnceLock::new();

pub(crate) fn big_text_on(host: &dyn Host) -> bool {
    setting_bool_or(&SET_BIG_TEXT, host, false)
}
static SET_BIG_TEXT: OnceLock<SettingKey> = OnceLock::new();

fn setting_specs() -> [(SettingSpec, &'static OnceLock<SettingKey>); 7] {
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
        (
            SettingSpec::range("hud_scale", "starguide.setting.hud_scale", 0.75, 2.0, 0.05, 1.0)
                .tooltip("starguide.setting.hud_scale.tooltip"),
            &SET_HUD_SCALE,
        ),
        (
            SettingSpec::choice(
                "hud_corner",
                "starguide.setting.hud_corner",
                vec![
                    "starguide.ui.corner_tl",
                    "starguide.ui.corner_tr",
                    "starguide.ui.corner_bl",
                    "starguide.ui.corner_br",
                ],
                0,
            )
            .tooltip("starguide.setting.hud_corner.tooltip"),
            &SET_HUD_CORNER,
        ),
    ]
}

fn setting_bool_or(cell: &'static OnceLock<SettingKey>, host: &dyn Host, default: bool) -> bool {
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
/// 客户端：待发命令队列（FIFO，避免同一帧连点互相覆盖）。
static PENDING: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// 客户端 → 服务端表现层事件计数（星点动画节拍）。
static FRAME_TICK: AtomicU32 = AtomicU32::new(0);
/// 网络实体 id → (玩家 uuid, 星辉位集, 余温剩余秒, 星翼冲刺剩余秒)。
/// 给 `living_speed` / `living_fall` / `living_flying_speed` 这类没有 Host 的钩子和客户端预测共用。
static BOON_CACHE: Mutex<Option<HashMap<u32, (u128, u32, u32, u32)>>> = Mutex::new(None);
/// 玩家 uuid → 最近一次受伤时的服务端 tick（归途「非战斗状态」判定）。
static HURT_AT: Mutex<Option<HashMap<u128, u32>>> = Mutex::new(None);
/// 玩家 uuid → 上次获得星焰抗火时的 tick（避免传送门反复触发）。
static EMBER_CD: Mutex<Option<HashMap<u128, u32>>> = Mutex::new(None);

fn set_hearth_cache(uuid: u128, hearth_left: u32, glide_left: Option<u32>) {
    if let Ok(mut g) = BOON_CACHE.lock() {
        if let Some(m) = g.as_mut() {
            for v in m.values_mut() {
                if v.0 == uuid {
                    v.2 = hearth_left;
                    if let Some(gl) = glide_left {
                        v.3 = gl;
                    }
                }
            }
        }
    }
}

fn set_glide_cache(uuid: u128, glide_left: u32) {
    if let Ok(mut g) = BOON_CACHE.lock() {
        if let Some(m) = g.as_mut() {
            for v in m.values_mut() {
                if v.0 == uuid {
                    v.3 = glide_left;
                }
            }
        }
    }
}
/// 玩家 uuid → (游戏日序号, 当天深脉挖矿已产出的星屑) —— 防止刷矿。
static ORE_DUST_DAY: Mutex<Option<HashMap<u128, (i32, i32)>>> = Mutex::new(None);

fn boon_cache_put(entity_id: u32, uuid: u128, st: &PlayerState) {
    if let Ok(mut g) = BOON_CACHE.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        m.insert(entity_id, (uuid, st.boons, st.hearth_left, st.glide_left));
    }
}

fn boon_cache_get(entity_id: u32) -> Option<(u128, u32, u32, u32)> {
    BOON_CACHE.lock().ok()?.as_ref()?.get(&entity_id).copied()
}
/// 客户端星图屏状态。
static UI: OnceLock<Mutex<ChartUi>> = OnceLock::new();

pub(crate) fn ui() -> &'static Mutex<ChartUi> {
    UI.get_or_init(|| Mutex::new(ChartUi::default()))
}

pub(crate) fn close_flag() -> &'static AtomicBool {
    &CLOSE_SCREEN
}

pub(crate) fn next_frame() -> u32 {
    FRAME_TICK.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

pub(crate) fn now_frame_value() -> u32 {
    FRAME_TICK.load(Ordering::Relaxed)
}

pub(crate) fn server_day_now() -> i32 {
    (Starguide::now() / hints::DAY) as i32
}

/// 星图屏上一个控件的行为。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Tab(ui_theme::Tab),
    Chip(usize),
    Node(usize),
    Track,
    Untrack,
    Hint,
    Skip,
    Close,
    BountyTake(u16),
    BountyDrop(usize),
    ShopBuy(usize),
    BoonSelect(usize),
    CompKind(usize),
    Recall,
    Mark(usize),
    Warp(usize),
    DismissNotice,
}

/// 星图屏的客户端状态。
pub(crate) struct ChartUi {
    pub state: Option<PlayerState>,
    pub tab: ui_theme::Tab,
    pub chapter: usize,
    pub selected: usize,
    pub boon_sel: usize,
    pub comp_kind: usize,
    pub scroll: f32,
    pub notice: Option<(String, u32)>,
    pub hits: Vec<(ui_theme::Rect, Act)>,
}

impl Default for ChartUi {
    fn default() -> Self {
        Self {
            state: None,
            tab: ui_theme::Tab::Chart,
            chapter: 0,
            selected: 0,
            boon_sel: 0,
            comp_kind: 0,
            scroll: 0.0,
            notice: None,
            hits: Vec::new(),
        }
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
        let hint = if setting_bool_or(&SET_HINTS, host, true) {
            Self::tick_hint(&mut st, now)
        } else {
            None
        };
        let comp_news = compendium::collect_milestones(&mut st);

        if st == before {
            boon_cache_put(player.entity().id(), player.uuid(), &st);
            return p;
        }
        state_set(host, player, st.clone());
        boon_cache_put(player.entity().id(), player.uuid(), &st);
        Self::celebrate(host, player, &p, &actions, &news, &comp_news);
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
            if setting_bool_or(&SET_SFX, host, true) {
                Self::run_as(host, player, "/playsound minecraft:ui.button.click player @s ~ ~ ~ 0.5 1.5");
            }
        }
    }

    /// 表现层：全部走原版命令 + 原版文本组件。
    fn celebrate(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        p: &engine::Progress,
        actions: &[reward::Action],
        news: &BountyNews,
        comp_news: &[(usize, usize, i32)],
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
            if setting_bool_or(&SET_SFX, host, true) {
                Self::run_as(
                    host,
                    player,
                    "/playsound minecraft:entity.player.levelup player @s ~ ~ ~ 1 1.4",
                );
            }
        }
        for (ki, mi, dust) in comp_news {
            let kind = compendium_gen::KINDS.get(*ki).copied().unwrap_or("mobs");
            let title = Text::translate(&format!("starguide.compendium.{kind}"), vec![]);
            let pct = compendium_gen::MILESTONES.get(*mi).copied().unwrap_or(30);
            let _ = player.tell(
                host,
                Text::translate("starguide.msg.compendium_milestone", vec![title, Text::literal(pct.to_string()), Text::literal(dust.to_string())]),
            );
            if setting_bool_or(&SET_SFX, host, true) {
                Self::run_as(host, player, "/playsound minecraft:block.amethyst_block.chime player @s ~ ~ ~ 0.8 1.4");
            }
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

    pub(crate) fn queue_cmd(cmd: impl Into<String>) {
        if let Ok(mut p) = PENDING.lock() {
            let q = &mut *p;
            if q.len() < 8 {
                q.push_back(cmd.into());
            }
        }
    }


}


/// 服务端：批量记录图鉴发现（只改附件一次，并自动结算里程碑）。
fn record_compendium(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    blocks: &[String],
    items: &[String],
    biomes: &[String],
) {
    let Some(mut st) = state_get(host, player) else { return };
    let before_len = st.compendium.len();
    for b in blocks {
        compendium::record(&mut st, b);
    }
    for i in items {
        compendium::record(&mut st, i);
    }
    for b in biomes {
        compendium::record(&mut st, b);
    }
    let news = compendium::collect_milestones(&mut st);
    if st.compendium.len() != before_len || !news.is_empty() {
        state_set(host, player, st.clone());
        boon_cache_put(player.entity().id(), player.uuid(), &st);
        let news_empty = BountyNews::default();
        Starguide::celebrate(
            host,
            player,
            &engine::Progress::new(),
            &[],
            &news_empty,
            &news,
        );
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

/// `starguide:star_dust`：右键捏碎 1 个结晶，换成 3 点星屑货币（商店回购价 4 点，无套利）。
struct StarDustPart;

#[mod_api::sunrise_part]
impl ItemPart for StarDustPart {
    fn use_item(&self, host: HostSide<'_>, _event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        if let HostSide::Server(host) = host {
            if let Some(p) = host.players().acting_player() {
                let mut ok = false;
                if let Some(mut st) = state_get(host, p) {
                    st.dust = st.dust.saturating_add(shop::CRYSTAL_VALUE);
                    state_set(host, p, st);
                    ok = true;
                }
                if ok {
                    Starguide::run_as(host, p, "/clear @s starguide:star_dust 1");
                    if setting_bool_or(&SET_SFX, host, true) {
                        Starguide::run_as(host, p, "/playsound minecraft:block.amethyst_block.break player @s ~ ~ ~ 0.7 1.4");
                    }
                    let _ = p.action_bar(host, Text::translate("starguide.msg.dust_gain", vec![Text::literal(shop::CRYSTAL_VALUE.to_string())]));
                    return Some(InteractionResult::Consume);
                }
            }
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
        let star_dust = r.item_key("starguide:star_dust");
        let _ = r.item_part(star_dust, StarDustPart);
    }

    // ------------------------------ 命令 ------------------------------
    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(Command::new("starguide progress").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide hint").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide hint <quest:word>").executes(|h, _, inv| run_cmd(h, inv)));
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
        event.commands.push(Command::new("starguide bounty pick <slot:integer>").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide shop <item:word>").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide recall").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide mark <slot:integer>").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide warp <slot:integer>").executes(|h, _, inv| run_cmd(h, inv)));
        event.commands.push(Command::new("starguide skip <quest:word>").executes(|h, _, inv| run_cmd(h, inv)));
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
        let cmds: Vec<String> = PENDING
            .lock()
            .ok()
            .map(|mut q| {
                let n = q.len().min(2);
                q.drain(..n).collect()
            })
            .unwrap_or_default();
        if host.playing() {
            for cmd in cmds {
                let _ = host.send_chat(&cmd);
            }
        }
        if host.playing() {
            if let Some(st) = client_state(host) {
                if let Some(lp) = host.local_player() {
                    boon_cache_put(lp.entity().id(), lp.uuid(), &st);
                }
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
        screen::pointer_down(m[0], m[1]);
        Flow::Cancel
    }

    fn screen_mouse_dragged_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(SCREEN) {
            return Flow::Continue;
        }
        screen::pointer_drag(event.delta[0], event.delta[1]);
        Flow::Cancel
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(SCREEN) {
            return Flow::Continue;
        }
        let m = event.screen.mouse;
        screen::pointer_up(m[0], m[1]);
        Flow::Cancel
    }

    fn screen_key_pressed_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(SCREEN) {
            return Flow::Continue;
        }
        let key = event.key;
        if key == "key.keyboard.escape" {
            CLOSE_SCREEN.store(true, Ordering::Relaxed);
            return Flow::Cancel;
        }
        if !event.repeat {
            match key {
                "key.keyboard.k" => {
                    CLOSE_SCREEN.store(true, Ordering::Relaxed);
                    return Flow::Cancel;
                }
                "key.keyboard.tab" => {
                    screen::cycle_tab();
                    return Flow::Cancel;
                }
                "key.keyboard.left" | "key.keyboard.a" => {
                    screen::step_selection(-1);
                    return Flow::Cancel;
                }
                "key.keyboard.right" | "key.keyboard.d" => {
                    screen::step_selection(1);
                    return Flow::Cancel;
                }
                "key.keyboard.up" | "key.keyboard.w" => {
                    screen::scroll_by(-48.0);
                    return Flow::Cancel;
                }
                "key.keyboard.down" | "key.keyboard.s" => {
                    screen::scroll_by(48.0);
                    return Flow::Cancel;
                }
                _ => {}
            }
        }
        Flow::Continue
    }

    fn screen_mouse_scrolled_pre(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some(SCREEN) {
            return Flow::Continue;
        }
        let dy = event.scroll[1];
        if dy.abs() > 0.001 {
            screen::scroll_by((-dy as f32) * 32.0);
            return Flow::Cancel;
        }
        Flow::Continue
    }

    /// HUD 追踪层：底板 + 真文字 + 两条进度条 + 星屑胶囊（位置、缩放、紧凑模式都可在设置里调）。
    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if !host.playing() || !setting_bool_or(&SET_HUD_SHOWN, host, true) {
            return;
        }
        let compact = setting_bool_or(&SET_HUD_COMPACT, host, false);
        let scale = SET_HUD_SCALE
            .get()
            .and_then(|k| host.setting_f64(*k).ok())
            .map(|v| v as f32)
            .unwrap_or(1.0)
            .clamp(0.75, 2.0);
        let corner = match SET_HUD_CORNER.get().and_then(|k| host.setting_choice(*k).ok()).unwrap_or(0) {
            1 => ui::Corner::TopRight,
            2 => ui::Corner::BottomLeft,
            3 => ui::Corner::BottomRight,
            _ => ui::Corner::TopLeft,
        };
        let draw = &mut *event.draw;
        let [sw, sh] = draw.size();

        let dust_txt = ui().lock().ok().and_then(|u| {
            u.state.as_ref().map(|s| {
                let t = Text::translate("starguide.hud.dust", vec![Text::literal(s.dust.to_string())]);
                host.text_string(&t)
            })
        });

        let Some(v) = Self::hud_view() else {
            let line = Text::translate(Self::hud_idle_key(), vec![]);
            let s = host.text_string(&line);
            let w = (draw.text_width(&s).clamp(48.0, 240.0) + 12.0) * scale;
            let h = 16.0 * scale;
            let x = match corner {
                ui::Corner::TopRight => sw - w - 4.0,
                _ => 4.0,
            };
            let y = match corner {
                ui::Corner::BottomLeft | ui::Corner::BottomRight => sh - h - 4.0,
                _ => 4.0,
            };
            draw.fill([x, y, w, h], 0x8800_0000);
            draw.text_scaled(&s, [x + 6.0 * scale, y + 3.5 * scale], scale, 0xFFB0_B8C8, false);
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

        let max_w = if corner == ui::Corner::TopLeft || matches!(corner, ui::Corner::BottomLeft) {
            (sw * 0.46).max(80.0)
        } else {
            (sw * 0.46).max(80.0)
        };
        let w1 = (draw.text_width(&first) * scale).clamp(48.0, max_w - 14.0 * scale);
        let w2 = second
            .as_deref()
            .map(|s| (draw.text_width(s) * scale).min(max_w - 14.0 * scale))
            .unwrap_or(0.0);
        let w = (w1.max(w2) + 14.0 * scale).max(72.0 * scale);
        let base_h: f32 = if compact { 17.0 } else { 38.0 };
        let h = base_h * scale;
        let x = match corner {
            ui::Corner::TopRight => sw - w - 4.0,
            _ => 4.0,
        };
        let y = match corner {
            ui::Corner::BottomLeft | ui::Corner::BottomRight => sh - h - 4.0,
            _ => 4.0,
        };

        draw.fill_gradient([x, y, w, h], 0xC414_1F3A, 0xA60A_1020);
        draw.fill([x, y, 2.0, h], 0xFF7F_D4FF);
        draw.fill([x, y, w, 1.0], 0x667F_D4FF);
        draw.text_scaled(&first, [x + 5.0 * scale, y + 3.0 * scale], scale, 0xFFFF_FFFF, true);
        if let Some(second) = &second {
            draw.text_scaled(second, [x + 5.0 * scale, y + 15.0 * scale], scale, 0xFFCF_E8FF, false);
            let bx = x + 5.0 * scale;
            let bw = (w - 10.0 * scale).max(4.0);
            let y1 = y + 30.0 * scale;
            draw.fill([bx, y1, bw, 3.0 * scale], 0x55_FFFF_FF);
            let f1 = if v.total == 0 { 1.0 } else { (v.done as f32 / v.total as f32).clamp(0.0, 1.0) };
            draw.fill([bx, y1, (bw * f1).max(1.0), 3.0 * scale], 0xCC_7FD4_FF);
            let y2 = y + 35.0 * scale;
            draw.fill([bx, y2, bw, 2.0 * scale], 0x44_FFFF_FF);
            let f2 = if v.need == 0 { 1.0 } else { (v.cur as f32 / v.need as f32).clamp(0.0, 1.0) };
            draw.fill([bx, y2, (bw * f2).max(1.0), 2.0 * scale], 0xAA_FFD4_66);
        }

        // 星屑胶囊放在追踪条下方（紧凑/非紧凑都不遮挡）
        if let Some(dust_txt) = dust_txt {
            let dh = 16.0 * scale;
            let dy = y + h + 3.0;
            let dy = if matches!(corner, ui::Corner::BottomLeft | ui::Corner::BottomRight) {
                (y - dh - 3.0).max(2.0)
            } else {
                dy
            };
            let tw = (draw.text_width(&dust_txt) * scale).clamp(30.0, 130.0) + 18.0 * scale;
            let dx = if matches!(corner, ui::Corner::TopRight) { (x + w - tw).max(2.0) } else { x };
            draw.fill([dx, dy, tw, dh], 0xB814_1B2E);
            draw.fill([dx, dy + dh - 1.0, tw, 1.0], 0x66_FFD9_66);
            draw.fill([dx + 5.0 * scale, dy + 5.0 * scale, 5.0 * scale, 5.0 * scale], 0xFFFF_D966);
            draw.text_scaled(&dust_txt, [dx + 13.0 * scale, dy + 3.5 * scale], scale, 0xFFFF_D966, false);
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

            // 每秒衰减冷却/加速计时，同步到缓存供无 Host 的移动钩子使用
            if let Some(mut st0) = state_get(host, p) {
                if st0.warp_left > 0 || st0.hearth_left > 0 || st0.glide_left > 0 {
                    st0.warp_left = st0.warp_left.saturating_sub(1);
                    st0.hearth_left = st0.hearth_left.saturating_sub(1);
                    st0.glide_left = st0.glide_left.saturating_sub(1);
                    state_set(host, p, st0.clone());
                }
                boon_cache_put(p.entity().id(), p.uuid(), &st0);
            }

            // 图鉴采集：背包里首次出现的物品 + 当前所在群系
            let mut comp_items: Vec<String> = Vec::new();
            if inv_get_existing(host, p).is_none() {
                comp_items.extend(have.iter().map(|(k, _)| k.clone()));
            } else {
                comp_items.extend(gained.iter().map(|(k, _)| k.clone()));
            }
            let comp_biomes: Vec<String> = biome.iter().cloned().collect();
            record_compendium(host, p, &[], &comp_items, &comp_biomes);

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
        if let Some(mut st) = state_get(host, p) {
            if compendium::record(&mut st, &block) {
                let news = compendium::collect_milestones(&mut st);
                state_set(host, p, st.clone());
                Self::celebrate(host, p, &engine::Progress::new(), &[], &BountyNews::default(), &news);
            }
            // 深脉：挖到矿石时闪一下星芒粒子（星辉文案承诺的「矿石星芒提示」）
            if st.has_boon(boons::DEEPS) && boons::is_ore_block(&block) {
                let [bx, by, bz] = event.pos;
                let (px, py, pz) = (bx as f64 + 0.5, by as f64 + 0.5, bz as f64 + 0.5);
                Self::run_as(
                    host,
                    p,
                    &format!("/particle minecraft:end_rod {px} {py} {pz} 0.25 0.25 0.25 0.02 14 normal"),
                );
                if boons::is_precious_ore(&block) {
                    Self::run_as(
                        host,
                        p,
                        &format!("/particle minecraft:totem_of_undying {px} {py} {pz} 0.2 0.2 0.2 0.03 10 normal"),
                    );
                    // 稀有矿额外给 1 点星屑（每游戏日最多 10 次，防刷）
                    let day_no = (Starguide::now() / hints::DAY) as i32;
                    let mut award = false;
                    if let Ok(mut g) = ORE_DUST_DAY.lock() {
                        let m = g.get_or_insert_with(HashMap::new);
                        let entry = m.entry(p.uuid()).or_insert((day_no, 0));
                        if entry.0 != day_no {
                            *entry = (day_no, 0);
                        }
                        if entry.1 < 10 {
                            entry.1 += 1;
                            award = true;
                        }
                    }
                    if award {
                        if let Some(mut s2) = state_get(host, p) {
                            s2.dust = s2.dust.saturating_add(1);
                            state_set(host, p, s2);
                            let _ = p.action_bar(host, Text::translate("starguide.msg.dust_gain", vec![Text::literal("1")]));
                        }
                    }
                }
            }
        }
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

    /// `living_death`：按伤害来源归属击杀者（找不到玩家击杀者时回落到 acting player，兼容刷怪笼/摔落判定）。
    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        if event.cancelled || event.kind == "minecraft:player" {
            return Flow::Continue;
        }
        let killer = (event.source.causing > 0)
            .then(|| player_by_entity(host, event.source.causing as u32))
            .flatten()
            .or_else(|| host.players().acting_player());
        if let Some(p) = killer {
            Self::fire(host, p, Trig::Kill { entity: event.kind, n: 1 });
            let mob = event.kind.to_string();
            if let Some(mut st) = state_get(host, p) {
                if compendium::record(&mut st, &mob) {
                    let news = compendium::collect_milestones(&mut st);
                    state_set(host, p, st.clone());
                    boon_cache_put(p.entity().id(), p.uuid(), &st);
                    Self::celebrate(host, p, &engine::Progress::new(), &[], &BountyNews::default(), &news);
                }
            }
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
        if let Some(st) = state_get(host, p) {
            if st.has_boon(boons::EMBER) {
                let now = Starguide::now();
                let mut ok = true;
                if let Ok(mut g) = EMBER_CD.lock() {
                    let m = g.get_or_insert_with(HashMap::new);
                    if let Some(&last) = m.get(&p.uuid()) {
                        if now.saturating_sub(last) < boons::EMBER_COOLDOWN_SECS * 20 {
                            ok = false;
                        }
                    }
                    if ok {
                        m.insert(p.uuid(), now);
                    }
                }
                if ok {
                    Self::run_as(host, p, &format!("/effect give @s minecraft:fire_resistance {} 0 true", boons::EMBER_FIRE_SECS));
                    let _ = p.action_bar(host, Text::translate("starguide.msg.ember_proc", vec![]));
                }
            }
        }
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
        let Some(eid) = event.entity else { return };
        if eid <= 0 {
            return;
        }
        let Some(p) = player_by_entity(host, eid as u32) else { return };
        let (item, _n) = stack_id_count(host, event.stack);
        if item.is_empty() {
            return;
        }
        Self::fire(host, p, Trig::Eat { item: &item, n: 1 });
        if tag_match(host, "starguide:food", &item) {
            if let Some(mut st) = state_get(host, p) {
                if st.has_boon(boons::HEARTH) {
                    st.hearth_left = boons::HEARTH_DURATION_SECS;
                    set_hearth_cache(p.uuid(), st.hearth_left, None);
                    state_set(host, p, st);
                    let _ = p.action_bar(
                        host,
                        Text::translate("starguide.msg.hearth_proc", vec![Text::literal(boons::HEARTH_DURATION_SECS.to_string())]),
                    );
                }
            }
        }
    }

    // ------------------------------ 星辉效果钩子 ------------------------------

    /// 晨露：每天第一次自然睡醒时获得再生与饱和，并记录床的位置供「星引归途」使用。
    fn player_bed_leave(&self, host: &mut dyn ServerHost, event: &mut PlayerBedLeaveEvent<'_>) {
        let Some(p) = host.player(event.player) else { return };
        // 死亡/床失效强制唤醒也记录床坐标（这样归途依然找得到床），但只有非强制唤醒给晨露
        if let Some(mut st) = state_get(host, p) {
            let dim = p.dimension(host).map(|d| d.as_str().to_string()).unwrap_or_else(|| "minecraft:overworld".to_string());
            st.last_bed = Some(boons::Mark { dim, x: event.pos[0], y: event.pos[1], z: event.pos[2], yaw: 0.0 });
            let day_now = server_day_now();
            let dawn = st.has_boon(boons::DAWN) && !event.wake_immediately && st.dawn_day != day_now;
            if dawn {
                st.dawn_day = day_now;
            }
            state_set(host, p, st);
            if dawn {
                Self::run_as(host, p, "/effect give @s minecraft:regeneration 10 0 true");
                Self::run_as(host, p, "/effect give @s minecraft:saturation 2 0 true");
                Self::run_as(host, p, "/particle minecraft:happy_villager ~ ~1.2 ~ 0.4 0.4 0.4 0.02 12 normal");
                if setting_bool_or(&SET_SFX, host, true) {
                    Self::run_as(host, p, "/playsound minecraft:block.amethyst_block.resonate player @s ~ ~ ~ 0.5 1.5");
                }
                let _ = p.action_bar(host, Text::translate("starguide.msg.dawn_proc", vec![]));
            }
        }
    }

    /// 余温：加速在 `living_speed` 里按剩余秒数生效（双端同源，预测不漂移）。
    fn living_speed(&self, _ctx: &dyn LoopContext, event: &mut LivingSpeedEvent<'_>) {
        if event.kind != "minecraft:player" {
            return;
        }
        if let Some((_u, bits, hearth, _g)) = boon_cache_get(event.entity) {
            if state::u32_get(bits, boons::HEARTH) && hearth > 0 {
                event.speed *= boons::HEARTH_SPEED_MULT;
            }
        }
    }

    /// 星翼：滑翔冲刺期间空中飞行速度提升。
    fn living_flying_speed(&self, _ctx: &dyn LoopContext, event: &mut LivingFlyingSpeedEvent<'_>) {
        if event.kind != "minecraft:player" {
            return;
        }
        if let Some((_u, bits, _h, glide)) = boon_cache_get(event.entity) {
            if state::u32_get(bits, boons::GATE) && glide > 0 {
                event.speed *= boons::GATE_GLIDE_MULT;
            }
        }
    }

    /// 星翼：摔落减伤 30%。
    fn living_fall(&self, _ctx: &dyn LoopContext, event: &mut LivingFallEvent<'_>) -> Flow {
        if event.kind == "minecraft:player" && !event.cancelled {
            if let Some((_u, bits, _h, _g)) = boon_cache_get(event.entity) {
                if state::u32_get(bits, boons::GATE) {
                    // multiplier 与 distance 只改一个，避免双重减免（distance 只乘 multiplier）
                    event.multiplier *= boons::GATE_FALL_MULT;
                }
            }
        }
        Flow::Continue
    }

    /// 星翼：展开鞘翅滑翔时给一个短暂推进。
    fn entity_toggle_glide(&self, host: &mut dyn ServerHost, event: &mut EntityToggleGlideEvent<'_>) {
        if !event.gliding {
            return;
        }
        let Some(p) = host.player(event.player) else { return };
        if let Some(mut st) = state_get(host, p) {
            if st.has_boon(boons::GATE) {
                st.glide_left = 6;
                set_glide_cache(p.uuid(), 6);
                state_set(host, p, st);
            }
        }
    }

    /// 星翼：使用烟花火箭推进后短暂加速。
    fn player_elytra_boost(&self, host: &mut dyn ServerHost, event: &mut PlayerElytraBoostEvent<'_>) {
        let Some(p) = host.player(event.player) else { return };
        if let Some(mut st) = state_get(host, p) {
            if st.has_boon(boons::GATE) {
                st.glide_left = 8;
                set_glide_cache(p.uuid(), 8);
                state_set(host, p, st);
            }
        }
    }

    /// 深脉：挖掘石/矿类方块速度 +25%（取该位置方块的 `requires_correct_tool` 判断石矿类）。
    fn player_break_speed(&self, host: HostSide<'_>, event: &mut PlayerBreakSpeedEvent) -> Flow {
        if event.cancelled || event.new_speed <= 0.0 {
            return Flow::Continue;
        }
        if let Some((_u, bits, _h, _g)) = boon_cache_get(event.player) {
            if state::u32_get(bits, boons::DEEPS) {
                let h: &dyn Host = match host {
                    HostSide::Server(h) => &*h,
                    HostSide::Client(h) => &*h,
                };
                let needs_pick = h
                    .entity(event.player)
                    .and_then(|e| e.level(h))
                    .and_then(|lv| lv.block_state(h, event.pos))
                    .and_then(|bs| h.block_states().requires_correct_tool(bs))
                    .unwrap_or(true);
                if needs_pick {
                    event.new_speed *= boons::DEEPS_BREAK_MULT;
                }
            }
        }
        Flow::Continue
    }

    /// 记录玩家最近一次被打中的时间（星引归途「非战斗状态」判定）。
    fn living_damage_post(&self, _level: &mut dyn HitHost, event: &mut LivingDamagePostEvent<'_>) {
        if event.entity < 0 {
            return;
        }
        if let Some((uuid, _, _, _)) = boon_cache_get(event.entity as u32) {
            if let Ok(mut g) = HURT_AT.lock() {
                g.get_or_insert_with(HashMap::new).insert(uuid, Starguide::now());
            }
        }
    }
}

// ============================================================================
// 星图屏：画 (客户端) —— 视觉实现集中在 `screen.rs`
// ============================================================================

impl Starguide {
    fn draw_chart(host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32; 2]) {
        screen::draw(host, draw, mouse);
    }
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
            let only_q = arg_word(inv, "quest").as_deref().and_then(engine::quest_index);
            let mut quests: Vec<u16> = match only_q {
                Some(qi) if engine::is_active(&st, qi) => vec![qi],
                Some(_) => Vec::new(),
                None => st.active.iter().map(|a| a.quest).collect(),
            };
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
                let msg = if only_q.is_some() {
                    Text::translate("starguide.msg.hint_locked", vec![])
                } else {
                    Text::translate("starguide.msg.hint_none", vec![])
                };
                let _ = player.tell(host, msg);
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
                            Text::translate("starguide.msg.track_ok", vec![title]),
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
            Some("pick") => {
                let bi = arg_int(inv, "slot").unwrap_or(0);
                if bi < 0 || (bi as usize) >= pack_gen::BOUNTIES.len() {
                    let _ = player.tell(host, Text::translate("starguide.msg.not_found", vec![Text::literal(bi.to_string())]));
                } else {
                    let bi = bi as u16;
                    let b = &pack_gen::BOUNTIES[bi as usize];
                    let title = Text::translate(&format!("starguide.bounty.{}.title", b.id), vec![]);
                    if st.bounties.iter().any(|s| !s.is_empty() && s.index == bi) {
                        let _ = player.tell(host, Text::translate("starguide.msg.already_taken", vec![title]));
                    } else if !bounty::unlocked(&st, b) {
                        let _ = player.tell(host, Text::translate("starguide.msg.locked", vec![]));
                    } else if st.bounties.iter().filter(|s| !s.is_empty()).count() >= bounty::SLOTS {
                        let _ = player.tell(host, Text::translate("starguide.msg.bounty_full", vec![]));
                    } else if bounty::take(&mut st.bounties, bi, Starguide::now() as u64).is_some() {
                        state_set(host, player, st);
                        let _ = player.tell(host, Text::translate("starguide.msg.bounty_taken", vec![title]));
                    }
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
            let mut pick: Option<u16> = arg_word(inv, "quest").as_deref().and_then(engine::quest_index);
            if let Some(qi) = pick {
                if !is_skippable(&st, qi) {
                    pick = None;
                }
            }
            if pick.is_none() && st.track >= 0 {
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
        "shop" => {
            let want = arg_word(inv, "item").unwrap_or_default();
            match shop::index_of(&want) {
                None => {
                    let _ = player.tell(host, Text::translate("starguide.msg.not_found", vec![Text::literal(want)]));
                }
                Some(idx) => {
                    let mut cmds: Vec<String> = Vec::new();
                    let cost = shop::CATALOG[idx].cost;
                    if shop::buy(&mut st, idx, &mut cmds) {
                        state_set(host, player, st);
                        for c in &cmds {
                            Starguide::run_as(host, player, c);
                        }
                        if setting_bool_or(&SET_SFX, host, true) {
                            Starguide::run_as(host, player, "/playsound minecraft:block.amethyst_block.resonate player @s ~ ~ ~ 0.8 1.2");
                        }
                        let name = Text::translate(&format!("starguide.shop.{}.name", shop::CATALOG[idx].id), vec![]);
                        let _ = player.tell(host, Text::translate("starguide.msg.shop_bought", vec![name, Text::literal(cost.to_string())]));
                    } else {
                        let _ = player.tell(host, Text::translate("starguide.msg.no_dust", vec![]));
                    }
                }
            }
        }
        "mark" => {
            if !st.has_boon(boons::WILDS) {
                let b = Text::translate("starguide.boon.wilds", vec![]);
                let _ = player.tell(host, Text::translate("starguide.msg.need_boon", vec![b]));
            } else {
                let slot = arg_int(inv, "slot").unwrap_or(1).clamp(1, 2) as usize - 1;
                if let Some(pos) = position_of(host, player) {
                    let dim = player.dimension(host).map(|d| d.as_str().to_string()).unwrap_or_else(|| "minecraft:overworld".to_string());
                    let rot = player.entity().rotation(host).unwrap_or([0.0, 0.0]);
                    st.marks[slot] = Some(boons::Mark {
                        dim,
                        x: pos[0].floor() as i32,
                        y: pos[1].floor() as i32,
                        z: pos[2].floor() as i32,
                        yaw: rot[0],
                    });
                    state_set(host, player, st);
                    let _ = player.tell(
                        host,
                        Text::translate(
                            "starguide.msg.mark_saved",
                            vec![Text::literal((slot + 1).to_string()), Text::literal(format!("{}, {}, {}", pos[0].floor() as i32, pos[1].floor() as i32, pos[2].floor() as i32))],
                        ),
                    );
                }
            }
        }
        "warp" => {
            if !st.has_boon(boons::WILDS) {
                let b = Text::translate("starguide.boon.wilds", vec![]);
                let _ = player.tell(host, Text::translate("starguide.msg.need_boon", vec![b]));
            } else if st.warp_left > 0 {
                let _ = player.tell(host, Text::translate("starguide.msg.warp_cd", vec![Text::literal(st.warp_left.to_string())]));
            } else {
                let slot = arg_int(inv, "slot").unwrap_or(1).clamp(1, 2) as usize - 1;
                match st.marks[slot].clone() {
                    None => {
                        let _ = player.tell(host, Text::translate("starguide.msg.mark_empty", vec![Text::literal((slot + 1).to_string())]));
                    }
                    Some(mk) => {
                        let e = player.entity();
                        let ok = e.teleport_to_level(host, &mk.dim, [mk.x as f64 + 0.5, mk.y as f64, mk.z as f64 + 0.5], Some([mk.yaw, 0.0]));
                        if ok {
                            st.warp_left = boons::WARP_COOLDOWN_SECS;
                            state_set(host, player, st);
                            Starguide::run_as(host, player, "/particle minecraft:portal ~ ~1 ~ 0.3 0.5 0.3 0.2 40 normal");
                            Starguide::run_as(host, player, "/playsound minecraft:entity.enderman.teleport player @s ~ ~ ~ 0.6 1.2");
                            let _ = player.tell(host, Text::translate("starguide.msg.warp_done", vec![Text::literal((slot + 1).to_string())]));
                        } else {
                            let _ = player.tell(host, Text::translate("starguide.msg.warp_fail", vec![]));
                        }
                    }
                }
            }
        }
        "recall" => {
            if !st.has_boon(boons::STARFALL) {
                let b = Text::translate("starguide.boon.starfall", vec![]);
                let _ = player.tell(host, Text::translate("starguide.msg.need_boon", vec![b]));
            } else {
                let day_now = (Starguide::now() / hints::DAY) as i32;
                if st.recall_day == day_now {
                    let _ = player.tell(host, Text::translate("starguide.msg.recall_used", vec![]));
                } else if !recall_target_usable(host, player, &st) {
                    // 区分「战斗中」与「床没了」：下面 recall_target_usable 分别判断，这里给统一清晰提示
                    let msg = if in_combat(host, player.uuid()) { "starguide.msg.in_combat" } else { "starguide.msg.no_bed" };
                    let _ = player.tell(host, Text::translate(msg, vec![]));
                } else if let Some(bed) = st.last_bed.clone() {
                    let e = player.entity();
                    // 站在床旁边安全落点（床上方一格 + 侧面偏移，避免卡进床里窒息）
                    let ok = e.teleport_to_level(
                        host,
                        &bed.dim,
                        [bed.x as f64 + 0.5, bed.y as f64 + 1.05, bed.z as f64 + 1.5],
                        Some([bed.yaw, 0.0]),
                    );
                    if ok {
                        st.recall_day = day_now;
                        state_set(host, player, st);
                        Starguide::run_as(host, player, "/particle minecraft:portal ~ ~1 ~ 0.4 0.5 0.4 0.2 50 normal");
                        Starguide::run_as(host, player, "/playsound minecraft:entity.enderman.teleport player @s ~ ~ ~ 0.7 0.8");
                        let _ = player.tell(host, Text::translate("starguide.msg.recall_done", vec![]));
                    } else {
                        let _ = player.tell(host, Text::translate("starguide.msg.warp_fail", vec![]));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(0)
}

/// 最近一次被打中是否在 `RECALL_COMBAT_WINDOW_SECS` 秒内。
fn in_combat(host: &mut dyn ServerHost, uuid: u128) -> bool {
    let now = Starguide::now();
    HURT_AT
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&uuid).copied()))
        .map(|t| now.saturating_sub(t) < boons::RECALL_COMBAT_WINDOW_SECS * 20)
        .unwrap_or(false)
        || {
            let _ = host;
            false
        }
}

/// 归途目标是否可用：不在战斗中、知道床的位置（下界/末地不允许回主世界床，避免穿门卡死，要求在当前维度）。
fn recall_target_usable(host: &mut dyn ServerHost, player: PlayerRef, st: &PlayerState) -> bool {
    if in_combat(host, player.uuid()) {
        return false;
    }
    let Some(bed) = &st.last_bed else { return false };
    let cur_dim = player.dimension(host).map(|d| d.as_str().to_string()).unwrap_or_default();
    cur_dim == bed.dim
}
