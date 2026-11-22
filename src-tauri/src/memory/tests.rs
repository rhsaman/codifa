use super::*;
use crate::memory_store::Scope;
use serde_json::json;
use std::{path::PathBuf,sync::Mutex};
pub(crate) static DATA_DIR_LOCK:Mutex<()>=Mutex::new(());
fn root(n:&str)->PathBuf{let p=std::env::temp_dir().join(format!("codifa-memory-{n}-{}",std::process::id()));let _=std::fs::remove_dir_all(&p);std::fs::create_dir_all(&p).unwrap();p}
fn ws(s:&str)->Scope{Scope::Workspace{workspace_id:s.into()}}
#[test]fn adds_dedupes_and_searches(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("search");let v=add_scoped(&r,"uv manages python packages","long_term",&ws("/w"),"test").unwrap();assert_eq!(v["ok"],json!(true));assert!(add_scoped(&r,"uv manages python packages","long_term",&ws("/w"),"test").unwrap()["skipped"].is_string());assert_eq!(search_scoped(&r,"python packages",&ws("/w"),15).unwrap().len(),1);assert!(search_scoped(&r,"python",&ws("/else"),15).unwrap().is_empty());let _=std::fs::remove_dir_all(&r);}
#[test]fn knowledge_isolated_by_business(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("knowledge");crate::memory_store::ensure_business(&r,"business:one","One").unwrap();crate::memory_store::ensure_business(&r,"business:two","Two").unwrap();crate::memory_store::save_knowledge(&r,"business:one","fact","Ships Fridays","owner").unwrap();assert!(crate::memory_store::recall(&r,"Fridays",Some("business:two"),None,None,10).unwrap().is_empty());let _=std::fs::remove_dir_all(&r);}
#[test]fn scope_owner_deletion_and_phone_normalization(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("delete");let v=add_scoped(&r,"private details","long_term",&ws("/a"),"test").unwrap();let mid=v["memory"].as_str().unwrap();assert!(!delete_scoped(&r,mid,&ws("/b")).unwrap());assert!(delete_scoped(&r,mid,&ws("/a")).unwrap());assert_eq!(crate::memory_store::normalize_phone("+1 (555) 010-20"),"155501020");let _=std::fs::remove_dir_all(&r);}
#[test]fn one_phone_is_one_customer_across_channels(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("customer-phone");crate::memory_store::ensure_business(&r,"business:one","One").unwrap();let tg=crate::memory_store::resolve_customer(&r,"business:one","telegram","111","+1 (555) 010-20","ali").unwrap();let bale=crate::memory_store::resolve_customer(&r,"business:one","bale","999","155501020","").unwrap();assert_eq!(tg,bale,"the same phone is the same person, whichever channel they write from");let other=crate::memory_store::resolve_customer(&r,"business:one","telegram","112","+1 (555) 010-21","sara").unwrap();assert_ne!(tg,other);assert!(crate::memory_store::resolve_customer(&r,"business:one","telegram","113","","anon").is_err(),"a channel id alone identifies nobody");let _=std::fs::remove_dir_all(&r);}
#[test]fn a_thread_deletion_drops_the_note_an_unresolved_owner_answer_left(){
    let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("forget-chat");
    let key=crate::memory_store::thread_workspace("soc-9");
    add_scoped(&r,"kept privately","long_term",&ws(&key),"owner_answer").unwrap();
    crate::memory_store::forget_chat(&r,"soc-9").unwrap();
    assert!(crate::memory_store::search(&r,"privately",&ws(&key),10).unwrap().is_empty(),"the thread's own key dies with the thread");
    let _=std::fs::remove_dir_all(&r);
}
#[test]fn customer_data_filter_is_closed_world(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    assert!(crate::memory_store::answer_has_customer_data("Pay you back later","","","",None),"second person speaks TO one customer");
    assert!(crate::memory_store::answer_has_customer_data("سفارش ۱۲۳۴ آماده است","","","",None),"a numbered order belongs to one customer, in any digit shape");
    assert!(crate::memory_store::answer_has_customer_data("Invoice #7 is paid","","","",None),"punctuation between keyword and number must not hide it");
    assert!(crate::memory_store::answer_has_customer_data("reach @ali tomorrow","","ali","",None),"a handle is caught with or without its @");
    assert!(!crate::memory_store::answer_has_customer_data("youtube tutorials are on our site","","","",None),"a word CONTAINING you is not second person");
    assert!(!crate::memory_store::answer_has_customer_data("پلن پایه ۴۹۰ تومان است","","","",None),"a price is general business knowledge");
}
#[test]fn long_multibyte_text_is_cut_without_panicking(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("utf8");let long="🙂".repeat(12_000);let v=add_scoped(&r,&long,"long_term",&ws("/utf"),"test").unwrap();assert_eq!(v["saved"],json!(true),"a cut inside a multi-byte char must not panic");let _=std::fs::remove_dir_all(&r);}

/// A thread keeps the platform id (replies go there) AND the phone identity.
/// The phone one wins for memory, so writing from the other channel does not
/// orphan the notes under a platform id the person no longer uses.
#[test]fn the_phone_identity_wins_over_the_platform_id(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let mut soc=serde_json::Map::new();
    soc.insert("customerId".into(),json!(987654321));
    soc.insert("customerRef".into(),json!("c-phone-1"));
    assert_eq!(crate::memory_store::customer_key(&soc).as_deref(),Some("c-phone-1"));
    // Without a resolved phone the platform id is all there is — still better
    // than no scope at all.
    soc.remove("customerRef");
    assert_eq!(crate::memory_store::customer_key(&soc).as_deref(),Some("987654321"));
    // An empty value is never a key: `owner_id` is NOT NULL and must not be ''.
    soc.insert("customerId".into(),json!(""));
    assert_eq!(crate::memory_store::customer_key(&soc),None);
}

/// The pre-SQLite file stored `Q: … / A: …` pairs. Only the answer is business
/// knowledge; the question and any note naming one customer stay behind.
#[test]fn legacy_import_keeps_answers_only(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("legacy-answer");
    let legacy=r.join("memory").join("memories.jsonl");
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    let rows=[
        json!({"content":"Q: قیمت پلن چنده؟\nA: پلن پایه ۴۹۰ تومان است","project_id":"soc::bot::sb-1"}),
        json!({"content":"Q: سفارش من کو؟\nA: سفارش ۱۲۳۴ فردا می‌رسد","project_id":"soc::bot::sb-1"}),
        json!({"content":"ارسال به سراسر کشور","project_id":"soc::bot::sb-1"}),
    ];
    let text=rows.iter().map(|v|v.to_string()).collect::<Vec<_>>().join("\n");
    std::fs::write(&legacy,text).unwrap();
    let moved=crate::memory_store::migrate_legacy(&r,&legacy).unwrap();
    let business=crate::memory_store::business_for_bot(&r,"sb-1").unwrap().unwrap();
    let kept=crate::memory_store::list_knowledge(&r,&business).unwrap();
    let all:Vec<&str>=kept.iter().filter_map(|v|v["content"].as_str()).collect();
    assert!(all.contains(&"پلن پایه ۴۹۰ تومان است"),"only the answer half is knowledge: {all:?}");
    assert!(all.iter().all(|c|!c.contains("Q:")),"the customer's question never migrates: {all:?}");
    assert!(all.iter().all(|c|!c.contains("سفارش ۱۲۳۴")),"a note naming one order stays out: {all:?}");
    assert_eq!(moved,2,"the answer-only row and the plain fact moved, the customer note did not");
    let _=std::fs::remove_dir_all(&r);
}
