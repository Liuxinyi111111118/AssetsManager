//! 统计聚合路由：总量 / 总值、状态分布、分组 / 分类分布与位置统计。

use super::ok;
use crate::http::Response;
use crate::json::{self, Value};
use crate::store::Store;
use std::collections::{BTreeMap, HashMap, HashSet};

/// 统计：总量/总值、状态分布、分类分布、标签分布（兴趣/工作流归组）、仓库库存。
pub(super) fn stats(store: &Store) -> Response {
    store.read(|st| {
        let mut asset_count = 0u64;
        let mut sku_count = 0u64;
        let mut asset_value = 0f64;
        let mut stock_value = 0f64;
        let mut retail_value = 0f64;
        let mut status_dist: BTreeMap<String, u64> = BTreeMap::new();
        let mut status_value_dist: BTreeMap<String, f64> = BTreeMap::new();
        let mut category_dist: BTreeMap<String, (u64, f64)> = BTreeMap::new();
        let mut group_dist: BTreeMap<String, (u64, f64)> = BTreeMap::new();
        let mut tag_dist: BTreeMap<String, (u64, u64)> = BTreeMap::new(); // (总数, 闲置数)
        let mut in_use = 0u64;
        let mut composite_count = 0u64;
        let mut sub_count = 0u64;
        let mut part_parents: HashSet<u64> = HashSet::new();
        for it in st.items.values() {
            if it.deleted || it.parent_id == 0 {
                continue;
            }
            if it.rel == "part" {
                part_parents.insert(it.parent_id);
            } else if it.rel == "sub" {
                sub_count += 1;
            }
        }
        for it in st.items.values() {
            if it.deleted {
                continue;
            }
            // 组成零件已并入组合物品，不重复计入数量与价值
            if it.rel == "part" {
                continue;
            }
            let cat = if it.category.is_empty() { "未分类" } else { &it.category };
            let grp = if it.group.is_empty() { "未分组" } else { &it.group };
            if it.kind == "asset" {
                asset_count += 1;
                asset_value += it.cost;
                *status_dist.entry(it.status.clone()).or_insert(0) += 1;
                *status_value_dist.entry(it.status.clone()).or_insert(0.0) += it.cost;
                let e = category_dist.entry(cat.to_string()).or_insert((0, 0.0));
                e.0 += 1;
                e.1 += it.cost;
                let g = group_dist.entry(grp.to_string()).or_insert((0, 0.0));
                g.0 += 1;
                g.1 += it.cost;
                if it.status == "在用" {
                    in_use += 1;
                }
                if part_parents.contains(&it.id) {
                    composite_count += 1;
                }
                for t in &it.tags {
                    let e = tag_dist.entry(t.clone()).or_insert((0, 0));
                    e.0 += 1;
                    if it.status == "闲置" {
                        e.1 += 1;
                    }
                }
            } else {
                sku_count += 1;
                let total: i64 = st.stock.iter().filter(|((i, _), _)| *i == it.id).map(|(_, q)| *q).sum();
                stock_value += it.cost * total as f64;
                retail_value += it.price * total as f64;
                let e = category_dist.entry(cat.to_string()).or_insert((0, 0.0));
                e.0 += 1;
                e.1 += it.cost * total as f64;
                let g = group_dist.entry(grp.to_string()).or_insert((0, 0.0));
                g.0 += 1;
                g.1 += it.cost * total as f64;
            }
        }
        let loc_stats: Vec<Value> = {
            // 位置统计 = 该位置的资产件数 + 商品库存件数（组成零件已并入组合，不重复计数）
            let mut asset_by_loc: HashMap<u64, u64> = HashMap::new();
            for it in st.items.values() {
                if it.deleted || it.kind != "asset" || it.rel == "part" || it.location_id == 0 {
                    continue;
                }
                *asset_by_loc.entry(it.location_id).or_insert(0) += 1;
            }
            let mut locs: Vec<(&u64, &String)> = st.locations.iter().collect();
            locs.sort_by_key(|(id, _)| **id);
            locs
                .iter()
                .map(|(id, name)| {
                    let sku_qty: i64 = st.stock.iter().filter(|((_, l), _)| l == *id).map(|(_, q)| *q).sum();
                    let asset_cnt = *asset_by_loc.get(*id).unwrap_or(&0);
                    let total = asset_cnt + sku_qty.max(0) as u64;
                    json::obj(vec![
                        ("id", json::n(**id as f64)),
                        ("name", json::s(name)),
                        ("asset_count", json::n(asset_cnt as f64)),
                        ("sku_qty", json::n(sku_qty as f64)),
                        ("total_qty", json::n(total as f64)),
                    ])
                })
                .collect()
        };
        let util = if asset_count > 0 { in_use as f64 / asset_count as f64 } else { 0.0 };
        ok(json::obj(vec![
            ("asset_count", json::n(asset_count as f64)),
            ("sku_count", json::n(sku_count as f64)),
            ("asset_value", json::n(asset_value)),
            ("stock_cost_value", json::n(stock_value)),
            ("stock_retail_value", json::n(retail_value)),
            ("utilization", json::n(util)),
            ("composite_count", json::n(composite_count as f64)),
            ("sub_count", json::n(sub_count as f64)),
            ("status_dist", map_count_json(&status_dist)),
            ("status_value_dist", Value::Obj(
                status_value_dist.iter().map(|(k, v)| (k.clone(), json::n(*v))).collect(),
            )),
            ("category_dist", Value::Arr(
                category_dist.iter().map(|(k, (c, v))| {
                    json::obj(vec![("category", json::s(k)), ("count", json::n(*c as f64)), ("value", json::n(*v))])
                }).collect(),
            )),
            ("group_dist", Value::Arr(
                group_dist.iter().map(|(k, (c, v))| {
                    json::obj(vec![("group", json::s(k)), ("count", json::n(*c as f64)), ("value", json::n(*v))])
                }).collect(),
            )),
            ("tag_dist", Value::Arr(
                tag_dist.iter().map(|(k, (c, idle))| {
                    json::obj(vec![("tag", json::s(k)), ("count", json::n(*c as f64)), ("idle", json::n(*idle as f64))])
                }).collect(),
            )),
            ("locations", Value::Arr(loc_stats)),
        ]))
    })
}

fn map_count_json(m: &BTreeMap<String, u64>) -> Value {
    Value::Obj(m.iter().map(|(k, v)| (k.clone(), json::n(*v as f64))).collect())
}
