use super::*;
use crate::memory_store::Scope;
use serde_json::json;
use std::{path::PathBuf,sync::Mutex};
pub(crate) static DATA_DIR_LOCK:Mutex<()>=Mutex::new(());
fn root(n:&str)->PathBuf{let p=std::env::temp_dir().join(format!("codifa-memory-{n}-{}",std::process::id()));let _=std::fs::remove_dir_all(&p);std::fs::create_dir_all(&p).unwrap();p}
fn ws(s:&str)->Scope{Scope::Workspace{workspace_id:s.into()}}
#[test]fn adds_dedupes_and_searches(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("search");let v=add_scoped(&r,"uv manages python packages","long_term",&ws("/w"),"test").unwrap();assert_eq!(v["ok"],json!(true));assert!(add_scoped(&r,"uv manages python packages","long_term",&ws("/w"),"test").unwrap()["skipped"].is_string());assert_eq!(search_scoped(&r,"python packages",&ws("/w"),15).unwrap().len(),1);assert!(search_scoped(&r,"python",&ws("/else"),15).unwrap().is_empty());let _=std::fs::remove_dir_all(&r);}
#[test]fn auto_recall_needs_two_shared_terms_and_ranks_by_hits(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("autorecall");
    add_scoped(&r,"uv manages python packages","long_term",&ws("/w"),"test").unwrap();
    add_scoped(&r,"the renderer folds compaction tails","long_term",&ws("/w"),"test").unwrap();
    // One shared word is noise: any note naming docker would ride along on
    // every docker question.
    assert!(crate::memory_store::auto_recall(&r,"docker compose up again",&ws("/w"),3).unwrap().is_empty());
    // Fewer eligible terms in the prompt than the bar cannot match at all.
    assert!(crate::memory_store::auto_recall(&r,"uv",&ws("/w"),3).unwrap().is_empty());
    let hits=crate::memory_store::auto_recall(&r,"how does uv manage python packages",&ws("/w"),3).unwrap();
    assert_eq!(hits.len(),1);
    assert_eq!(hits[0]["content"],json!("uv manages python packages"));
    assert!(hits[0]["id"].is_string(),"the id must travel so delete_memory can reach it");
    // A LONG prompt (>12 eligible terms) sharing only two words is probably
    // coincidence — the bar rises to three and nothing surfaces.
    let long_two="python packages and the quick brown fox jumps over a lazy dog while someone writes another random sentence here";
    assert!(crate::memory_store::auto_recall(&r,long_two,&ws("/w"),3).unwrap().is_empty(),"two shared words in a 14-term prompt must not recall");
    let _=std::fs::remove_dir_all(&r);
}
#[test]fn auto_recall_matches_persian_and_keeps_scope(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("autorecall-fa");
    let first=add_scoped(&r,"قیمت محصولات در فایل تنظیمات","long_term",&ws("/fa"),"test").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    add_scoped(&r,"قیمت محصولات در فایل تنظیمات","long_term",&ws("/fa"),"test").unwrap();
    // Unicode word runs keep Persian whole; both terms of the prompt match,
    // and the identical second note is a dedup no-op, so one row stays.
    let hits=crate::memory_store::auto_recall(&r,"قیمت محصولات چیه",&ws("/fa"),3).unwrap();
    assert_eq!(hits.len(),1);
    assert_eq!(hits[0]["id"],first["memory"]);
    assert!(crate::memory_store::auto_recall(&r,"قیمت محصولات چیه",&ws("/other"),3).unwrap().is_empty(),"recall is scoped: another workspace sees nothing");
    let _=std::fs::remove_dir_all(&r);
}
#[test]fn knowledge_isolated_by_business(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("knowledge");crate::memory_store::ensure_business(&r,"business:one","One").unwrap();crate::memory_store::ensure_business(&r,"business:two","Two").unwrap();crate::memory_store::save_knowledge(&r,"business:one","fact","Ships Fridays","owner").unwrap();assert!(crate::memory_store::recall(&r,"Fridays",Some("business:two"),None,None,10).unwrap().is_empty());let _=std::fs::remove_dir_all(&r);}
#[test]fn scope_owner_deletion_and_phone_normalization(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("delete");let v=add_scoped(&r,"private details","long_term",&ws("/a"),"test").unwrap();let mid=v["memory"].as_str().unwrap();assert!(!delete_scoped(&r,mid,&ws("/b")).unwrap());assert!(delete_scoped(&r,mid,&ws("/a")).unwrap());assert_eq!(crate::memory_store::normalize_phone("+1 (555) 010-20"),"155501020");let _=std::fs::remove_dir_all(&r);}
#[test]fn one_phone_is_one_customer_across_channels(){let _g=DATA_DIR_LOCK.lock().unwrap();let r=root("customer-phone");crate::memory_store::ensure_business(&r,"business:one","One").unwrap();let tg=crate::memory_store::resolve_customer(&r,"business:one","telegram","111","+1 (555) 010-20","ali").unwrap();let bale=crate::memory_store::resolve_customer(&r,"business:one","bale","999","155501020","").unwrap();assert_eq!(tg,bale,"the same phone is the same person, whichever channel they write from");let other=crate::memory_store::resolve_customer(&r,"business:one","telegram","112","+1 (555) 010-21","sara").unwrap();assert_ne!(tg,other);assert!(crate::memory_store::resolve_customer(&r,"business:one","telegram","113","","anon").is_err(),"a channel id alone identifies nobody");let _=std::fs::remove_dir_all(&r);}
/// «چقدره» and «هزینه» share no root, so without the table the row scores zero
/// and the agent escalates a question the shop had already answered.
#[test]
fn synonyms_bridge_the_customers_word_to_the_owners_word(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("synonyms");
    crate::memory_store::ensure_business(&r,"business:syn","S").unwrap();
    crate::memory_store::save_knowledge(&r,"business:syn","fact","هزینه ارسال به شیراز ۵۰ هزار تومان است","owner").unwrap();
    assert!(crate::memory_store::recall_knowledge(&r,"business:syn","چقدره",None,10).unwrap().is_empty(),"without the table the customer's word matches nothing");
    let groups=crate::memory_store::synonym_groups(&r);
    assert!(!groups.is_empty(),"the shipped template must seed the data root");
    let bridged=crate::memory_store::recall_knowledge_with_synonyms(&r,"business:syn","چقدره",None,10,&groups).unwrap();
    assert_eq!(bridged.len(),1,"«چقدره» must reach «هزینه»: {bridged:?}");
    let _=std::fs::remove_dir_all(&r);
}
/// Padding an empty result with the newest rows shipped unrelated knowledge to
/// the model, which then answered from it confidently.
#[test]
fn an_unrelated_question_returns_nothing_instead_of_the_newest_rows(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("nopad");
    crate::memory_store::ensure_business(&r,"business:np","N").unwrap();
    crate::memory_store::save_knowledge(&r,"business:np","fact","دراژه ۳ تومان است","owner").unwrap();
    let rows=crate::memory_store::recall_knowledge(&r,"business:np","ساعت کاری بانک",None,10).unwrap();
    assert!(rows.is_empty(),"no shared word must return nothing: {rows:?}");
    let _=std::fs::remove_dir_all(&r);
}
/// A word sitting in most of the base cannot identify a row; the rare word can.
#[test]
fn a_word_in_every_row_does_not_outrank_the_rare_one(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("idf");
    crate::memory_store::ensure_business(&r,"business:idf","I").unwrap();
    for _ in 0..8{crate::memory_store::save_knowledge(&r,"business:idf","fact","قیمت‌ها به تومان است","owner").unwrap();}
    crate::memory_store::save_knowledge(&r,"business:idf","fact","قیمت دراژه ۳ تومان","owner").unwrap();
    let rows=crate::memory_store::recall_knowledge(&r,"business:idf","قیمت دراژه",None,10).unwrap();
    assert!(rows.first().and_then(|r|r["content"].as_str()).is_some_and(|c|c.contains("دراژه")),"the rare word must win: {rows:?}");
    let _=std::fs::remove_dir_all(&r);
}
/// `contains` let the three-letter «است» hit «استان» and score a row that never
/// mentioned it.
#[test]
fn a_short_word_does_not_match_inside_a_longer_one(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("boundary");
    crate::memory_store::ensure_business(&r,"business:b","B").unwrap();
    crate::memory_store::save_knowledge(&r,"business:b","fact","استان فارس","owner").unwrap();
    assert!(crate::memory_store::recall_knowledge(&r,"business:b","است",None,10).unwrap().is_empty(),"«است» must not hit «استان»");
    let _=std::fs::remove_dir_all(&r);
}
/// The table is the shop's file, not a constant: replacing it replaces the whole
/// set of groups, and an unreadable file degrades to plain keyword scoring.
#[test]
fn the_synonym_table_is_the_shops_own_file(){
    let _g=DATA_DIR_LOCK.lock().unwrap();
    let r=root("synfile");
    assert!(!crate::memory_store::synonym_groups(&r).is_empty(),"first use seeds the template");
    let path=r.join("knowledge-synonyms.json");
    std::fs::write(&path,r#"{"version":1,"groups":[["رزرو","بوکینگ"]]}"#).unwrap();
    let own=crate::memory_store::synonym_groups(&r);
    assert_eq!(own.len(),1,"the shop's file is the whole table: {own:?}");
    assert!(own[0].contains(&"بوکینگ".to_string()));
    std::fs::write(&path,"not json").unwrap();
    assert!(crate::memory_store::synonym_groups(&r).is_empty(),"a broken file must degrade, not panic");
    let _=std::fs::remove_dir_all(&r);
}
#[test]fn folding_is_what_makes_two_spellings_one_word(){
    // The knowledge section compares blocks with `contains`, so it must fold
    // FIRST: a zero-width non-joiner or an Arabic letter variant would otherwise
    // score the block zero and drop the answer that settles the question.
    assert_eq!(crate::memory_store::fold_for_match("می\u{200c}رسه"),"میرسه");
    assert_eq!(crate::memory_store::fold_for_match("علي"),crate::memory_store::fold_for_match("علی"));
}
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
