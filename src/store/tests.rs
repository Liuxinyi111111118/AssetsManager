//! 存储层单元测试：崩溃恢复、幂等重放、库存规则、关联与组合规则。

use super::*;


fn test_dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test-data")
        .join(format!("{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

fn create_asset(store: &Store, name: &str) -> u64 {
    let r = store
        .submit(json::obj(vec![
            ("type", json::s("create")),
            ("data", json::obj(vec![("kind", json::s("asset")), ("name", json::s(name))])),
        ]))
        .unwrap();
    r.get("id").unwrap().as_i64().unwrap() as u64
}

fn create_sku(store: &Store, name: &str) -> u64 {
    let r = store
        .submit(json::obj(vec![
            ("type", json::s("create")),
            ("data", json::obj(vec![("kind", json::s("sku")), ("name", json::s(name))])),
        ]))
        .unwrap();
    r.get("id").unwrap().as_i64().unwrap() as u64
}

#[test]
fn crud_and_status() {
    let dir = test_dir("crud");
    let store = Store::open(&dir).unwrap();
    let id = create_asset(&store, "笔记本电脑");
    store
        .submit(json::obj(vec![
            ("type", json::s("update")),
            ("item_id", json::n(id as f64)),
            ("data", json::obj(vec![("cost", json::n(6999)), ("tags", Value::Arr(vec![json::s("工作")]))])),
        ]))
        .unwrap();
    store
        .submit(json::obj(vec![
            ("type", json::s("status")),
            ("item_id", json::n(id as f64)),
            ("to_status", json::s("借出")),
        ]))
        .unwrap();
    store.read(|st| {
        let it = &st.items[&id];
        assert_eq!(it.cost, 6999.0);
        assert_eq!(it.status, "借出");
        assert_eq!(it.tags, vec!["工作".to_string()]);
    });
    // 非法状态拒绝
    assert!(store
        .submit(json::obj(vec![
            ("type", json::s("status")),
            ("item_id", json::n(id as f64)),
            ("to_status", json::s("丢失")),
        ]))
        .is_err());
    store.submit(json::obj(vec![("type", json::s("delete")), ("item_id", json::n(id as f64))])).unwrap();
    store.read(|st| assert!(st.items[&id].deleted));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stock_rules() {
    let dir = test_dir("stock");
    let store = Store::open(&dir).unwrap();
    let id = create_sku(&store, "可乐 330ml");
    let op = |typ: &str, delta: i64| {
        store.submit(json::obj(vec![
            ("type", json::s(typ)),
            ("item_id", json::n(id as f64)),
            ("loc", json::n(1)),
            ("delta", json::n(delta as f64)),
        ]))
    };
    op("in", 100).unwrap();
    op("out", 30).unwrap();
    assert!(op("out", 1000).is_err(), "超库存出库必须拒绝");
    assert!(op("in", -5).is_err());
    store.read(|st| assert_eq!(st.stock[&(id, 1)], 70));
    // 移仓
    store.submit(json::obj(vec![("type", json::s("loc_create")), ("name", json::s("二号仓"))])).unwrap();
    store
        .submit(json::obj(vec![
            ("type", json::s("transfer")),
            ("item_id", json::n(id as f64)),
            ("loc", json::n(1)),
            ("to_loc", json::n(2)),
            ("delta", json::n(20)),
        ]))
        .unwrap();
    store.read(|st| {
        assert_eq!(st.stock[&(id, 1)], 50);
        assert_eq!(st.stock[&(id, 2)], 20);
    });
    // 盘点到 5
    store
        .submit(json::obj(vec![
            ("type", json::s("adjust")),
            ("item_id", json::n(id as f64)),
            ("loc", json::n(2)),
            ("qty", json::n(5)),
        ]))
        .unwrap();
    store.read(|st| assert_eq!(st.stock[&(id, 2)], 5));
    // 有库存不许删
    assert!(store.submit(json::obj(vec![("type", json::s("delete")), ("item_id", json::n(id as f64))])).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn replay_after_reopen() {
    let dir = test_dir("replay");
    let id;
    {
        let store = Store::open(&dir).unwrap();
        id = create_asset(&store, "相机");
        let sku = create_sku(&store, "电池");
        store
            .submit(json::obj(vec![
                ("type", json::s("in")),
                ("item_id", json::n(sku as f64)),
                ("loc", json::n(1)),
                ("delta", json::n(8)),
            ]))
            .unwrap();
        store
            .submit(json::obj(vec![
                ("type", json::s("adjust")),
                ("item_id", json::n(sku as f64)),
                ("loc", json::n(1)),
                ("qty", json::n(6)),
            ]))
            .unwrap();
    } // drop Store → 写线程退出
    std::thread::sleep(std::time::Duration::from_millis(50));
    let store = Store::open(&dir).unwrap();
    store.read(|st| {
        assert_eq!(st.items[&id].name, "相机");
        assert_eq!(st.stock.values().sum::<i64>(), 6);
        assert_eq!(st.seq, 4);
    });
    // 重放后继续写，id 不冲突
    let id2 = create_asset(&store, "镜头");
    assert!(id2 > id);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn truncated_tail_recovery_and_seq_idempotent() {
    let dir = test_dir("trunc");
    {
        let store = Store::open(&dir).unwrap();
        create_asset(&store, "书桌");
        create_asset(&store, "椅子");
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
    let ledger = dir.join("ledger.jsonl");
    let full = fs::read_to_string(&ledger).unwrap();
    // 模拟崩溃：追加半行 + 重复最后一条完整事件（seq 幂等）
    let last_line = full.lines().last().unwrap().to_string();
    let mut broken = full.clone();
    broken.push_str(&last_line);
    broken.push('\n');
    broken.push_str("{\"seq\":3,\"type\":\"cre"); // 半行
    fs::write(&ledger, broken).unwrap();
    let store = Store::open(&dir).unwrap();
    store.read(|st| {
        assert_eq!(st.items.len(), 2, "重复事件不得重复应用");
        assert_eq!(st.seq, 2);
    });
    // 恢复后可继续写
    create_asset(&store, "台灯");
    store.read(|st| assert_eq!(st.items.len(), 3));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_and_replay_mix() {
    let dir = test_dir("snap");
    {
        let store = Store::open(&dir).unwrap();
        for i in 0..5 {
            create_asset(&store, &format!("资产{i}"));
        }
        store.compact().unwrap();
        create_asset(&store, "快照后新增");
    }
    std::thread::sleep(std::time::Duration::from_millis(50));
    let store = Store::open(&dir).unwrap();
    store.read(|st| {
        assert_eq!(st.items.len(), 6);
        assert_eq!(st.seq, 6);
    });
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failed_write_leaves_no_trace() {
    let dir = test_dir("notrace");
    let store = Store::open(&dir).unwrap();
    let id = create_sku(&store, "矿泉水");
    assert!(store
        .submit(json::obj(vec![
            ("type", json::s("out")),
            ("item_id", json::n(id as f64)),
            ("loc", json::n(1)),
            ("delta", json::n(1)),
        ]))
        .is_err());
    let ledger = fs::read_to_string(dir.join("ledger.jsonl")).unwrap();
    assert_eq!(ledger.lines().count(), 1, "失败操作不得写日志");
    store.read(|st| assert_eq!(st.seq, 1));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn link_unlink_and_composite_rules() {
    let dir = test_dir("link");
    let store = Store::open(&dir).unwrap();
    let laptop = create_asset(&store, "笔记本");
    let ram = create_asset(&store, "内存条");
    let ssd = create_asset(&store, "固态硬盘");
    let sku = create_sku(&store, "鼠标");
    // 关联为附属子物品
    store
        .submit(json::obj(vec![
            ("type", json::s("link")),
            ("item_id", json::n(laptop as f64)),
            ("child_id", json::n(ram as f64)),
            ("rel", json::s("sub")),
        ]))
        .unwrap();
    // 重复归属拒绝：一个条目只能归属一个父物品
    assert!(store
        .submit(json::obj(vec![
            ("type", json::s("link")),
            ("item_id", json::n(ssd as f64)),
            ("child_id", json::n(ram as f64)),
            ("rel", json::s("sub")),
        ]))
        .is_err());
    // 循环引用拒绝
    assert!(store
        .submit(json::obj(vec![
            ("type", json::s("link")),
            ("item_id", json::n(ram as f64)),
            ("child_id", json::n(laptop as f64)),
            ("rel", json::s("sub")),
        ]))
        .is_err());
    // 商品不参与关联
    assert!(store
        .submit(json::obj(vec![
            ("type", json::s("link")),
            ("item_id", json::n(laptop as f64)),
            ("child_id", json::n(sku as f64)),
            ("rel", json::s("sub")),
        ]))
        .is_err());
    // 组成零件
    store
        .submit(json::obj(vec![
            ("type", json::s("link")),
            ("item_id", json::n(laptop as f64)),
            ("child_id", json::n(ssd as f64)),
            ("rel", json::s("part")),
        ]))
        .unwrap();
    // 已并入的零件同样可以流转状态；有子项不可删除
    store
        .submit(json::obj(vec![
            ("type", json::s("status")),
            ("item_id", json::n(ssd as f64)),
            ("to_status", json::s("闲置")),
        ]))
        .unwrap();
    assert!(store
        .submit(json::obj(vec![("type", json::s("delete")), ("item_id", json::n(laptop as f64))]))
        .is_err());
    store.read(|st| {
        assert_eq!(st.items[&ram].parent_id, laptop);
        assert_eq!(st.items[&ram].rel, "sub");
        assert_eq!(st.items[&ssd].parent_id, laptop);
        assert_eq!(st.items[&ssd].rel, "part");
        assert_eq!(st.items[&ssd].status, "闲置");
    });
    // 解除与拆解
    store
        .submit(json::obj(vec![
            ("type", json::s("unlink")),
            ("item_id", json::n(laptop as f64)),
            ("child_id", json::n(ram as f64)),
        ]))
        .unwrap();
    assert!(store
        .submit(json::obj(vec![
            ("type", json::s("unlink")),
            ("item_id", json::n(laptop as f64)),
            ("child_id", json::n(ram as f64)),
        ]))
        .is_err());
    store.read(|st| {
        assert_eq!(st.items[&ram].parent_id, 0);
        assert!(st.items[&ram].rel.is_empty());
    });
    // 压缩快照后重开，关系保留
    store.compact().unwrap();
    drop(store);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let store = Store::open(&dir).unwrap();
    store.read(|st| {
        assert_eq!(st.items[&ssd].parent_id, laptop);
        assert_eq!(st.items[&ssd].rel, "part");
    });
    let _ = fs::remove_dir_all(&dir);
}
