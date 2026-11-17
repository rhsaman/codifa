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
