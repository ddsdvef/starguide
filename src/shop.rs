//! 星屑兑换商店（纯逻辑，不依赖 mod_api，可 `cargo test`）。
//!
//! 星屑是账号内进度货币（存在 `PlayerState.dust`）；实物 `starguide:star_dust`（星屑结晶）
//! 用于交易/存储，右键捏碎 1 个换 3 点星屑——定价保证「用星屑买点数」无法刷钱：
//! 商店里买 1 个结晶要 4 点，捏碎只回 3 点。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShopItem {
    pub id: &'static str,
    /// 价格（星屑点数）
    pub cost: i32,
    /// 图标物品（原版或模组物品 id）
    pub icon: &'static str,
    /// 第二个图标（组合礼包时展示，空则不画）
    pub icon2: &'static str,
    /// 兑换后发放的物品 `(物品 id, 数量)` 列表
    pub items: &'static [(&'static str, u32)],
}

pub const CATALOG: &[ShopItem] = &[
    ShopItem {
        id: "hint",
        cost: 6,
        icon: "starguide:hint_scroll",
        icon2: "",
        items: &[("starguide:hint_scroll", 2)],
    },
    ShopItem {
        id: "skip",
        cost: 14,
        icon: "starguide:skip_scroll",
        icon2: "",
        items: &[("starguide:skip_scroll", 1)],
    },
    ShopItem {
        id: "crystal",
        cost: 4,
        icon: "starguide:star_dust",
        icon2: "",
        items: &[("starguide:star_dust", 1)],
    },
    ShopItem {
        id: "food",
        cost: 8,
        icon: "minecraft:cooked_beef",
        icon2: "minecraft:bread",
        items: &[("minecraft:cooked_beef", 12), ("minecraft:bread", 8)],
    },
    ShopItem {
        id: "mine",
        cost: 10,
        icon: "minecraft:torch",
        icon2: "minecraft:iron_ingot",
        items: &[("minecraft:torch", 32), ("minecraft:iron_ingot", 6)],
    },
    ShopItem {
        id: "xp",
        cost: 6,
        icon: "minecraft:experience_bottle",
        icon2: "",
        items: &[("minecraft:experience_bottle", 8)],
    },
    ShopItem {
        id: "pearl",
        cost: 18,
        icon: "minecraft:ender_pearl",
        icon2: "",
        items: &[("minecraft:ender_pearl", 4)],
    },
    ShopItem {
        id: "gapple",
        cost: 40,
        icon: "minecraft:golden_apple",
        icon2: "",
        items: &[("minecraft:golden_apple", 1)],
    },
];

pub fn index_of(id: &str) -> Option<usize> {
    CATALOG.iter().position(|s| s.id == id)
}

/// 检查余额是否足够。
pub fn can_afford(st_dust: i32, idx: usize) -> bool {
    CATALOG.get(idx).map(|s| st_dust >= s.cost).unwrap_or(false)
}

/// 执行兑换：扣款并把物品命令加进 `cmds`（`@s` = 购买者）。失败返回 false，不扣钱。
pub fn buy(st: &mut crate::state::PlayerState, idx: usize, cmds: &mut Vec<String>) -> bool {
    let Some(s) = CATALOG.get(idx) else { return false };
    if st.dust < s.cost {
        return false;
    }
    st.dust -= s.cost;
    for (item, n) in s.items {
        cmds.push(format!("/give @s {item} {n}"));
    }
    true
}

/// 星屑结晶（`starguide:star_dust`）捏碎给多少点。
pub const CRYSTAL_VALUE: i32 = 3;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::PlayerState;

    #[test]
    fn buy_deducts_dust_and_emits_gives() {
        let mut st = PlayerState::default();
        st.dust = 10;
        assert!(!can_afford(st.dust, index_of("pearl").unwrap()));
        let mut cmds = Vec::new();
        assert!(buy(&mut st, index_of("food").unwrap(), &mut cmds));
        assert_eq!(st.dust, 2);
        assert_eq!(cmds, vec!["/give @s minecraft:cooked_beef 12", "/give @s minecraft:bread 8"]);
    }

    #[test]
    fn insufficient_dust_never_goes_negative() {
        let mut st = PlayerState::default();
        st.dust = 1;
        let mut cmds = Vec::new();
        assert!(!buy(&mut st, index_of("hint").unwrap(), &mut cmds));
        assert_eq!(st.dust, 1);
        assert!(cmds.is_empty());
    }

    #[test]
    fn crystal_cannot_be_farmed_for_infinite_dust() {
        let idx = index_of("crystal").unwrap();
        assert!(CATALOG[idx].cost > CRYSTAL_VALUE, "buy cost must exceed crystal refund");
        assert_eq!(CATALOG.len(), 8);
    }
}
