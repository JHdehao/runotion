use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// 全局唯一主键（UUIDv7：按时间单调递增，多端离线并发创建零冲突）
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(String);

impl Id {
    pub fn new() -> Self {
        Self(Uuid::now_v7().to_string())
    }

    pub fn from_raw(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// 当前 UNIX 毫秒时间戳
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 混合逻辑时钟（Hybrid Logical Clock），支撑个人多端 Local-First 增量合并
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Hlc {
    pub wall_ms: i64,
    pub logical: u32,
    pub device_id: String,
}

impl Hlc {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            wall_ms: now_ms(),
            logical: 0,
            device_id: device_id.into(),
        }
    }

    /// 本地产生新事件时推进时钟
    pub fn tick(&mut self, physical_ms: i64) -> Self {
        if physical_ms > self.wall_ms {
            self.wall_ms = physical_ms;
            self.logical = 0;
        } else {
            self.logical = self.logical.saturating_add(1);
        }
        self.clone()
    }

    /// 收到远端事件时融合时钟
    pub fn observe(&mut self, remote: &Hlc, physical_ms: i64) -> Self {
        let max_wall = physical_ms.max(self.wall_ms).max(remote.wall_ms);
        if max_wall == self.wall_ms && max_wall == remote.wall_ms {
            self.logical = self.logical.max(remote.logical).saturating_add(1);
        } else if max_wall == self.wall_ms {
            self.logical = self.logical.saturating_add(1);
        } else if max_wall == remote.wall_ms {
            self.wall_ms = remote.wall_ms;
            self.logical = remote.logical.saturating_add(1);
        } else {
            self.wall_ms = max_wall;
            self.logical = 0;
        }
        self.clone()
    }

    /// 编码为可按字典序直接比较的固定宽字符串：`<16位hex毫秒>-<8位hex逻辑>-<device_id>`
    pub fn to_lex_string(&self) -> String {
        format!(
            "{:016x}-{:08x}-{}",
            self.wall_ms.max(0) as u64,
            self.logical,
            self.device_id
        )
    }

    pub fn from_lex_string(raw: &str) -> Option<Self> {
        let mut parts = raw.splitn(3, '-');
        let wall = u64::from_str_radix(parts.next()?, 16).ok()? as i64;
        let logical = u32::from_str_radix(parts.next()?, 16).ok()?;
        let device_id = parts.next()?.to_string();
        Some(Self {
            wall_ms: wall,
            logical,
            device_id,
        })
    }
}

/// 分数排序键（Fractional Indexing），支持在任意两个兄弟节点之间 O(1) 插入
/// 使用 62 进制有序字符集（0-9 A-Z a-z），避免重排整个列表。
pub mod position {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    const BASE: usize = 62;

    fn idx(b: u8) -> usize {
        DIGITS.iter().position(|&c| c == b).unwrap_or(0)
    }

    /// 返回严格位于 `prev` 与 `next` 之间的排序键（满足 `prev < out < next`）
    ///
    /// 当输入不满足 `prev < next`（例如多端离线合并产生重复 position）时，严格介于两者
    /// 之间的键不存在；此处退化为返回严格大于 `prev` 的键（`prev == next`）或最小键 `"0"`
    /// （`next` 为空），保证结果始终大于 `prev` 且不会静默产生越界值。
    pub fn between(prev: Option<&str>, next: Option<&str>) -> String {
        if let (Some(p), Some(n)) = (prev, next)
            && p >= n
        {
            return after(p);
        }
        if next.is_some_and(str::is_empty) {
            return "0".to_string();
        }
        let a = prev.unwrap_or("").as_bytes();
        let b = next.unwrap_or("").as_bytes();

        let mut out = Vec::new();
        let mut i = 0usize;

        loop {
            let da = if i < a.len() { idx(a[i]) } else { 0 };
            let db = if i < b.len() { idx(b[i]) } else { BASE };

            if da + 1 < db {
                let mid = (da + db) / 2;
                out.push(DIGITS[mid]);
                break;
            }
            if da == db {
                out.push(DIGITS[da]);
                i += 1;
                continue;
            }
            // da + 1 == db：借一位继续在低位找中点
            out.push(DIGITS[da]);
            i += 1;
            loop {
                let low = if i < a.len() { idx(a[i]) } else { 0 };
                if low + 1 < BASE {
                    let mid = (low + BASE) / 2;
                    out.push(DIGITS[mid]);
                    break;
                }
                out.push(DIGITS[BASE - 1]);
                i += 1;
            }
            break;
        }

        String::from_utf8(out).unwrap_or_else(|_| "V".to_string())
    }

    pub fn first() -> String {
        between(None, None)
    }

    pub fn after(prev: &str) -> String {
        between(Some(prev), None)
    }

    pub fn before(next: &str) -> String {
        between(None, Some(next))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn hlc_lex_order_matches_struct_order() {
        let mut clock = Hlc::new("dev-a");
        let a = clock.tick(1000);
        let b = clock.tick(1000);
        let c = clock.tick(1005);
        assert!(a.to_lex_string() < b.to_lex_string());
        assert!(b.to_lex_string() < c.to_lex_string());
        assert_eq!(Hlc::from_lex_string(&b.to_lex_string()), Some(b));
    }

    #[test]
    fn fractional_index_inserts_strictly_between() {
        let p1 = position::first();
        let p2 = position::after(&p1);
        let p3 = position::between(Some(&p1), Some(&p2));
        let p0 = position::before(&p1);
        assert!(p0 < p1);
        assert!(p1 < p3);
        assert!(p3 < p2);

        // 连续同侧插入 64 次保持严格有序
        let mut cur = p2.clone();
        for _ in 0..64 {
            let mid = position::between(Some(&p1), Some(&cur));
            assert!(p1 < mid && mid < cur);
            cur = mid;
        }
    }

    #[test]
    fn fractional_index_handles_equal_or_inverted_bounds() {
        // 多端同步产生重复 position 时，不再返回既不 > prev 也不 < next 的歧义值
        let p = "M".to_string();
        let eq = position::between(Some(&p), Some(&p));
        assert!(eq > p);
        let inverted = position::between(Some("Z"), Some("A"));
        assert!(inverted.as_str() > "Z");
        let empty_next = position::between(None, Some(""));
        assert_eq!(empty_next, "0");
    }
}
