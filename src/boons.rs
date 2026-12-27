//! 七条星辉的规则常量与纯逻辑计算（不依赖 mod_api，可 `cargo test`）。
//!
//! 位序与 `quest::BOONS` / 章节顺序完全一致：
//! 0 晨露 dawn / 1 余温 hearth / 2 深脉 deeps / 3 荒径 wilds / 4 星焰 ember / 5 星翼 gate / 6 星引归途 starfall。

pub const DAWN: usize = 0;
pub const HEARTH: usize = 1;
pub const DEEPS: usize = 2;
pub const WILDS: usize = 3;
pub const EMBER: usize = 4;
pub const GATE: usize = 5;
pub const STARFALL: usize = 6;

pub const TICKS_PER_SEC: u32 = 20;
/// 余温：进食后加速持续秒数与倍率。
pub const HEARTH_DURATION_SECS: u32 = 60;
pub const HEARTH_SPEED_MULT: f32 = 1.12;
/// 深脉：手持镐时挖掘速度倍率。
pub const DEEPS_BREAK_MULT: f32 = 1.25;
/// 荒径：传送冷却（秒）。
pub const WARP_COOLDOWN_SECS: u32 = 60;
/// 星焰：进入新维度的抗火秒数与最短触发间隔（秒）。
pub const EMBER_FIRE_SECS: u32 = 30;
pub const EMBER_COOLDOWN_SECS: u32 = 25;
/// 星翼：摔落伤害乘数（0.70 = 减伤 30%）与滑翔速度倍率。
pub const GATE_FALL_MULT: f32 = 0.70;
pub const GATE_GLIDE_MULT: f32 = 1.22;
/// 星焰在「星引归途」判定的战斗状态窗口（秒）。
pub const RECALL_COMBAT_WINDOW_SECS: u32 = 8;

/// 星辉 → 展示用的物品图标（界面画在徽记底座里）。
pub const BOON_ICONS: [&str; 7] = [
    "minecraft:ghast_tear",     // 晨露
    "minecraft:bread",          // 余温
    "minecraft:iron_pickaxe",   // 深脉
    "minecraft:compass",        // 荒径
    "minecraft:blaze_powder",   // 星焰
    "minecraft:feather",        // 星翼
    "minecraft:ender_pearl",    // 星引归途
];

/// 每个星辉由哪一章的星核点亮（未解锁时显示解锁来源）。
pub fn boon_source_chapter(idx: usize) -> Option<&'static str> {
    crate::pack_gen::CHAPTERS.get(idx).map(|c| c.id)
}

/// 余温加速当前是否生效。
pub fn hearth_active(until_tick: u32, now: u32) -> bool {
    now < until_tick
}

/// 星翼滑翔加速倍率。
pub fn glide_mult(has_wing: bool, gliding: bool, boost_until: u32, now: u32) -> f32 {
    if !has_wing {
        return 1.0;
    }
    let mut m = 1.0f32;
    if gliding {
        m *= GATE_GLIDE_MULT;
    }
    if now < boost_until {
        m *= 1.25;
    }
    m
}

/// 摔落伤害乘数（有星翼 ×0.70）。
pub fn fall_mult(has_wing: bool) -> f32 {
    if has_wing {
        GATE_FALL_MULT
    } else {
        1.0
    }
}

/// 深脉挖掘倍率（有深脉且主手是镐类物品 id）。
pub fn break_mult(has_deeps: bool, held_item: &str) -> f32 {
    if has_deeps && held_item.ends_with("_pickaxe") {
        DEEPS_BREAK_MULT
    } else {
        1.0
    }
}

/// 判断是否是「矿石」（深脉挖矿星芒提示 + 星屑产出用）。
pub fn is_ore_block(block_id: &str) -> bool {
    let short = block_id.rsplit(':').next().unwrap_or(block_id);
    short.ends_with("_ore") || short == "ancient_debris"
}

/// 稀有矿（给更多星屑提示）：钻石/绿宝石/远古残骸/下界金块类。
pub fn is_precious_ore(block_id: &str) -> bool {
    let short = block_id.rsplit(':').next().unwrap_or(block_id);
    matches!(
        short,
        "diamond_ore" | "deepslate_diamond_ore" | "emerald_ore" | "deepslate_emerald_ore" | "ancient_debris" | "nether_gold_ore"
    )
}

/// 一个星标（坐标 + 维度 + 朝向）。
#[derive(Clone, Debug)]
pub struct Mark {
    pub dim: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub yaw: f32,
}

impl PartialEq for Mark {
    fn eq(&self, other: &Self) -> bool {
        self.dim == other.dim
            && self.x == other.x
            && self.y == other.y
            && self.z == other.z
            && (self.yaw.to_bits() == other.yaw.to_bits() || (self.yaw - other.yaw).abs() < 1e-4)
    }
}
impl Eq for Mark {}


impl Mark {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::new();
        let dim = self.dim.as_bytes();
        v.extend_from_slice(&(dim.len() as u16).to_le_bytes());
        v.extend_from_slice(dim);
        v.extend_from_slice(&self.x.to_le_bytes());
        v.extend_from_slice(&self.y.to_le_bytes());
        v.extend_from_slice(&self.z.to_le_bytes());
        v.extend_from_slice(&self.yaw.to_le_bytes());
        v
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < 2 {
            return None;
        }
        let dl = u16::from_le_bytes([b[0], b[1]]) as usize;
        if b.len() < 2 + dl + 16 {
            return None;
        }
        let dim = std::str::from_utf8(&b[2..2 + dl]).ok()?.to_string();
        let o = 2 + dl;
        let x = i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let y = i32::from_le_bytes([b[o + 4], b[o + 5], b[o + 6], b[o + 7]]);
        let z = i32::from_le_bytes([b[o + 8], b[o + 9], b[o + 10], b[o + 11]]);
        let yaw = f32::from_le_bytes([b[o + 12], b[o + 13], b[o + 14], b[o + 15]]);
        Some(Self { dim, x, y, z, yaw })
    }
}

pub fn marks_to_bytes(marks: &[Option<Mark>; 2]) -> Vec<u8> {
    let mut out = Vec::new();
    for m in marks {
        match m {
            Some(mk) => {
                let b = mk.to_bytes();
                out.push(1);
                out.extend_from_slice(&(b.len() as u16).to_le_bytes());
                out.extend_from_slice(&b);
            }
            None => {
                out.extend_from_slice(&[0u8, 0u8, 0u8]);
            }
        }
    }
    out
}

pub fn marks_from_bytes(raw: &[u8]) -> [Option<Mark>; 2] {
    let mut out: [Option<Mark>; 2] = [None, None];
    let mut i = 0usize;
    for slot in out.iter_mut() {
        if i + 3 > raw.len() {
            break;
        }
        let n = u16::from_le_bytes([raw[i + 1], raw[i + 2]]) as usize;
        i += 3;
        if i + n > raw.len() {
            break;
        }
        if raw[i - 3] == 1 && n > 0 {
            *slot = Mark::from_bytes(&raw[i..i + n]);
        }
        i += n;
    }
    out
}

/// 从命令参数里解析槽位（支持 `1`/`2`/`i`/`ii`；缺省返回 None 由调用方决定默认槽）。
pub fn parse_slot(arg: Option<&str>) -> Option<usize> {
    match arg.map(|s| s.trim()) {
        Some("1") | Some("i") | Some("I") => Some(0),
        Some("2") | Some("ii") | Some("II") => Some(1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipliers_respect_boons_and_held_item() {
        assert_eq!(break_mult(false, "minecraft:diamond_pickaxe"), 1.0);
        assert_eq!(break_mult(true, "minecraft:diamond_pickaxe"), DEEPS_BREAK_MULT);
        assert_eq!(break_mult(true, "minecraft:iron_axe"), 1.0, "only pickaxes get mining speed");
        assert_eq!(fall_mult(false), 1.0);
        assert_eq!(fall_mult(true), 0.7);
        assert!(hearth_active(100, 50));
        assert!(!hearth_active(100, 100));
        assert!(glide_mult(true, true, 0, 50) > 1.0);
        assert_eq!(glide_mult(false, true, 500, 50), 1.0);
    }

    #[test]
    fn ore_detection() {
        assert!(is_ore_block("minecraft:iron_ore"));
        assert!(is_ore_block("minecraft:ancient_debris"));
        assert!(!is_ore_block("minecraft:stone"));
        assert!(is_precious_ore("minecraft:diamond_ore"));
        assert!(!is_precious_ore("minecraft:coal_ore"));
    }

    #[test]
    fn marks_serialize_roundtrip_and_dirty_safe() {
        let marks = [
            Some(Mark { dim: "minecraft:overworld".into(), x: -120, y: 64, z: 309, yaw: 90.0 }),
            None,
        ];
        let raw = marks_to_bytes(&marks);
        assert_eq!(marks_from_bytes(&raw), marks);

        // 有 2 号槽的情况
        let m2 = [None, Some(Mark { dim: "minecraft:the_nether".into(), x: 10, y: 70, z: -20, yaw: 0.0 })];
        assert_eq!(marks_from_bytes(&marks_to_bytes(&m2)), m2);

        // 垃圾数据不炸
        let garbage = marks_from_bytes(&[1, 250, 0, 1, 2]);
        assert_eq!(garbage, [None, None]);
        assert_eq!(parse_slot(Some("2")), Some(1));
        assert_eq!(parse_slot(Some("x")), None);
    }
}
