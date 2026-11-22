//! SQLite-backed scoped memory and shared business knowledge.
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Debug)]
pub enum Scope {
    Customer { business_id: String, customer_id: String },
    Workspace { workspace_id: String },
}

impl Scope {
    fn parts(&self) -> (&'static str, String, String) {
        match self {
            Self::Customer { business_id, customer_id } => ("customer", business_id.clone(), customer_id.clone()),
            Self::Workspace { workspace_id } => ("workspace", String::new(), workspace_id.clone()),
        }
    }
}

fn id() -> String { uuid::Uuid::new_v4().to_string() }
fn now() -> f64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or_default() }
fn trim_content(s: &str) -> String { s.trim().chars().take(20_000).collect() }
/// Fold ASCII, Persian (۰-۹, U+06F0) and Arabic-Indic (٠-٩, U+0660) digits to
/// their ASCII form, dropping every other character.
///
/// `char::to_digit(10)` accepts ASCII only, so a number shared from a Persian
/// keyboard used to normalize to a SHORTER string — a customer sharing ۰۹۱۲…
/// then silently failed the identity check and minted a second customer.
fn fold_digits(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            let d = match c {
                '0'..='9' => c as u32 - '0' as u32,
                '\u{06F0}'..='\u{06F9}' => c as u32 - 0x06F0,
                '\u{0660}'..='\u{0669}' => c as u32 - 0x0660,
                _ => return None,
            };
            char::from_digit(d, 10)
        })
        .collect()
}
pub fn normalize_phone(s: &str) -> String {
    fold_digits(s)
}
/// A digit in any of the three shapes a shop owner may type.
fn is_digit_shape(c: char) -> bool {
    matches!(c, '0'..='9' | '\u{06F0}'..='\u{06F9}' | '\u{0660}'..='\u{0669}')
}
/// Words that speak TO the customer rather than ABOUT the business. Latin
/// words are matched whole, so "your order" counts while "youtube" does not;
/// the Persian pronoun is a substring because it never fuses with the word
/// before it.
fn has_second_person(text: &str) -> bool {
    if text.contains("\u{634}\u{645}\u{627}") { return true; }
    text.split(|c: char| !c.is_alphanumeric())
        .any(|word| matches!(word, "you" | "your" | "yours" | "yourself"))
}
/// A numbered reference one customer owns: "order 1234", "سفارش ۱۲۳۴",
/// "invoice #7". The number may sit behind the punctuation a human types and
/// may be written in any digit shape — the phone number of a customer is folded
/// the same way, so both are caught before the text can reach shared knowledge.
fn has_order_reference(text: &str) -> bool {
    const KEYWORDS: [&str; 4] = ["order", "invoice", "\u{633}\u{641}\u{627}\u{631}\u{634}", "\u{641}\u{627}\u{6A9}\u{62A}\u{648}\u{631}"];
    KEYWORDS.iter().any(|key| {
        text.match_indices(key).any(|(at, _)| {
            text[at + key.len()..]
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '#' | ':' | '.' | '-'))
                .chars()
                .next()
                .is_some_and(is_digit_shape)
        })
    })
}
pub fn ensure_business(r: &Path, id: &str, name: &str) -> Result<(), String> {
    crate::db::with_conn(r, |c| { c.execute("INSERT OR IGNORE INTO businesses(id,name,created_at) VALUES(?1,?2,?3)", params![id,name,now()])?; Ok(()) })
}
pub fn bind_bot(r: &Path, business: &str, bot: &str) -> Result<(), String> {
    ensure_business(r, business, business)?;
    crate::db::with_conn(r, |c| { c.execute("INSERT OR IGNORE INTO business_bots(business_id,bot_id) VALUES(?1,?2)", params![business,bot])?; Ok(()) })
}
pub fn business_for_bot(r: &Path, bot: &str) -> Result<Option<String>, String> {
    crate::db::with_conn(r, |c| Ok(c.query_row("SELECT business_id FROM business_bots WHERE bot_id=?1", [bot], |x| x.get(0)).optional()?))
}
pub fn business_id_for_bot(r: &Path, bot: &str) -> Result<Option<String>, String> { business_for_bot(r, bot) }
/// Resolve a channel account to the business customer that owns it.
///
/// The PHONE the platform shared is the identity, never a channel id: the same
/// person reaching the shop through Telegram and Bale is one customer. A blank
/// number is refused instead of silently minting an unidentifiable row — the
/// caller asks for the contact share instead.
pub fn resolve_customer(r:&Path,b:&str,platform:&str,platform_id:&str,phone:&str,name:&str)->Result<String,String>{
    let phone=normalize_phone(phone);
    if phone.len()<7{return Err("a customer is identified by the phone they shared, not by a channel id".into())}
    let name=name.trim();
    crate::db::with_conn(r,|c|{
        c.execute("INSERT OR IGNORE INTO customers(id,business_id,phone,name,created_at) VALUES(?1,?2,?3,?4,?5)",params![id(),b,phone,name,now()])?;
        // The name arrives with a later contact share; fill an empty one.
        c.execute("UPDATE customers SET name=?3 WHERE business_id=?1 AND phone=?2 AND name='' AND ?3<>''",params![b,phone,name])?;
        let customer:String=c.query_row("SELECT id FROM customers WHERE business_id=?1 AND phone=?2",params![b,phone],|x|x.get(0))?;
        c.execute("INSERT INTO customer_channels(business_id,platform,platform_id,customer_id) VALUES(?1,?2,?3,?4) ON CONFLICT(business_id,platform,platform_id) DO UPDATE SET customer_id=excluded.customer_id",params![b,platform,platform_id,customer])?;
        Ok(customer)
    })
}
/// The phone a channel account already shared, read back through the
/// customers index: a RETURNING customer landing on a fresh thread (the old
/// one deleted, or a second channel) must never re-do the share-contact
/// dance — the gate stamps the thread from here and lets them talk.
pub fn known_customer_phone(r:&Path,b:&str,platform:&str,platform_id:&str)->Option<String>{
    crate::db::with_conn(r,|c|{
        Ok(c.query_row(
            "SELECT cu.phone FROM customer_channels ch JOIN customers cu ON cu.id=ch.customer_id \
             WHERE ch.business_id=?1 AND ch.platform=?2 AND ch.platform_id=?3 AND cu.phone<>''",
            params![b,platform,platform_id],
            |x|x.get(0),
        ).ok())
    }).ok().flatten()
}

pub fn add(r:&Path,content:&str,kind:&str,s:&Scope,source:&str)->Result<Value,String>{
    let text=trim_content(content); if text.is_empty(){return Ok(json!({"ok":false,"saved":false,"reason":"empty"}))}
    let (scope,b,o)=s.parts();let mid=id();let ts=now();
    let inserted=crate::db::with_conn(r,|c|{
        // The same note twice in the SAME scope is a no-op: a model retrying a
        // write must not grow the list, and the caller is told why.
        let dup:i64=c.query_row(
            "SELECT COUNT(*) FROM memories WHERE scope=?1 AND business_id=?2 AND owner_id=?3 AND content=?4",
            params![scope,b,o,text],|x|x.get(0))?;
        if dup>0{return Ok(false)}
        c.execute("INSERT INTO memories(id,scope,business_id,owner_id,memory_type,content,source,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?8)",params![mid,scope,b,o,kind,text,source,ts])?;
        Ok(true)
    })?;
    Ok(if inserted{
        json!({"ok":true,"saved":true,"memory":mid,"scope":scope})
    }else{
        json!({"ok":true,"saved":false,"skipped":"an identical note is already stored in this scope","scope":scope})
    })
}
pub fn search(r:&Path,q:&str,s:&Scope,limit:usize)->Result<Vec<Value>,String>{
    let (scope,b,o)=s.parts();
    crate::db::with_conn(r,|c|{
        let mut st=c.prepare("SELECT id,memory_type,content,source,created_at FROM memories WHERE scope=?1 AND business_id=?2 AND owner_id=?3 AND (expires_at IS NULL OR expires_at > ?4)")?;
        let rows=st.query_map(params![scope,b,o,now()],|x|Ok(json!({"id":x.get::<_,String>(0)?,"kind":x.get::<_,String>(1)?,"content":x.get::<_,String>(2)?,"source":x.get::<_,String>(3)?,"created_at":x.get::<_,f64>(4)?})))?;
        let mut all=Vec::new();for row in rows{let mut v=row?;let n=score(q,v["content"].as_str().unwrap_or(""));if n>0.0{v["score"]=json!(n);all.push(v)}}
        all.sort_by(|a,b|b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)));
        all.truncate(limit.max(1));Ok(all)
    })
}
pub fn delete(r:&Path,mid:&str,s:&Scope)->Result<bool,String>{
    let(sc,b,o)=s.parts();crate::db::with_conn(r,|c|Ok(c.execute("DELETE FROM memories WHERE id=?1 AND scope=?2 AND business_id=?3 AND owner_id=?4",params![mid,sc,b,o])?==1))
}
#[cfg(test)]
pub fn trim_for_test(r:&Path,s:&Scope,cap:usize)->Result<(),String>{
    let(sc,b,o)=s.parts();crate::db::with_conn(r,|c|{c.execute("DELETE FROM memories WHERE id IN (SELECT id FROM memories WHERE scope=?1 AND business_id=?2 AND owner_id=?3 ORDER BY created_at DESC LIMIT -1 OFFSET ?4)",params![sc,b,o,cap])?;Ok(())})
}
pub fn save_knowledge(r:&Path,b:&str,k:&str,text:&str,source:&str)->Result<String,String>{
    let t=trim_content(text);if t.is_empty(){return Err("knowledge text is empty".into())}
    let k=if ["policy","qa","fact"].contains(&k){k}else{"fact"};let mid=id();let ts=now();
    crate::db::with_conn(r,|c|{c.execute("INSERT INTO business_knowledge(id,business_id,kind,content,source,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)",params![mid,b,k,t,source,ts])?;Ok(())})?;Ok(mid)
}
/// Reject shared knowledge that may contain customer-specific details.
///
/// Closed world and default-deny: the question is "is any word of this about ONE
/// customer?", and every hint that it is keeps the text out of shared knowledge.
/// A handle is matched with or without the `@` it was stored with, because both
/// spellings name the same person.
pub fn answer_has_customer_data(answer:&str,name:&str,username:&str,phone:&str,customer_id:Option<&str>)->bool{
    let text=answer.to_lowercase();
    let mut identifiers=vec![name,username,phone];if let Some(id)=customer_id{identifiers.push(id);}
    for value in identifiers{
        let value=value.trim().trim_start_matches('@').to_lowercase();
        if value.len()>=3&&text.contains(&value){return true}
    }
    let phone_digits=fold_digits(phone);if phone_digits.len()>=7&&fold_digits(answer).contains(&phone_digits){return true}
    if has_second_person(&text){return true}
    has_order_reference(&text)
}
pub fn edit_knowledge(r:&Path,b:&str,mid:&str,text:&str)->Result<bool,String>{
    let t=trim_content(text);if t.is_empty(){return Err("knowledge text is empty".into())}
    crate::db::with_conn(r,|c|Ok(c.execute("UPDATE business_knowledge SET content=?1,vector='',embed_model='',updated_at=?2 WHERE business_id=?3 AND id=?4",params![t,now(),b,mid])?==1))
}
pub fn list_knowledge(r:&Path,b:&str)->Result<Vec<Value>,String>{
    crate::db::with_conn(r,|c|{
        let mut st=c.prepare("SELECT id,kind,content,source,created_at FROM business_knowledge WHERE business_id=?1 ORDER BY created_at DESC")?;
        let rows=st.query_map([b],|x|Ok(json!({"id":x.get::<_,String>(0)?,"kind":x.get::<_,String>(1)?,"content":x.get::<_,String>(2)?,"source":x.get::<_,String>(3)?,"created_at":x.get::<_,f64>(4)?})))?;
        let mut out=Vec::new();for row in rows{out.push(row?)}Ok(out)
    })
}
/// The businesses this desk knows, as `(id, name)`. A knowledge or customer
/// cascade always starts from this list, never from a guessed id.
pub fn list_businesses(r:&Path)->Result<Vec<(String,String)>,String>{
    crate::db::with_conn(r,|c|{
        let mut st=c.prepare("SELECT id,name FROM businesses ORDER BY created_at")?;
        let rows=st.query_map([],|x|Ok((x.get::<_,String>(0)?,x.get::<_,String>(1)?)))?;
        let mut out=Vec::new();for row in rows{out.push(row?)}Ok(out)
    })
}

/// Remove ONE knowledge row. Scoped by business, so a bot can only ever forget
/// its OWN business's rows.
pub fn delete_knowledge(r:&Path,b:&str,id:&str)->Result<bool,String>{
    crate::db::with_conn(r,|c|Ok(c.execute("DELETE FROM business_knowledge WHERE business_id=?1 AND id=?2",params![b,id])?==1))
}

pub fn recall(r:&Path,q:&str,b:Option<&str>,customer:Option<&str>,workspace:Option<&str>,limit:usize)->Result<Vec<Value>,String>{
    let mut out=Vec::new();
    if let Some(b)=b{out.extend(recall_knowledge(r,b,q,None,limit)?)}
    if let(Some(b),Some(c))=(b,customer){out.extend(search(r,q,&Scope::Customer{business_id:b.into(),customer_id:c.into()},limit)?.into_iter().map(|mut v|{v["source_type"]=json!("customer");v}))}
    if let Some(w)=workspace{out.extend(search(r,q,&Scope::Workspace{workspace_id:w.into()},limit)?.into_iter().map(|mut v|{v["source_type"]=json!("workspace");v}))}
    out.sort_by(|a,b|b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)));out.truncate(limit.max(1));Ok(out)
}
/// Remove every private note of one customer — the chat-delete cascade calls
/// this so a deleted thread does not leave its notes behind. A workspace
/// chat's notes are scoped by the workspace root, not by the chat, so they stay.
pub fn forget_customer(r:&Path,b:&str,c:&str)->Result<usize,String>{
    crate::db::with_conn(r,|x|Ok(x.execute("DELETE FROM memories WHERE scope='customer' AND business_id=?1 AND owner_id=?2",params![b,c])?))
}

/// The memory key a support thread writes to when it has no resolved customer.
/// It matches the key such a thread already uses for its own workspace notes.
pub fn thread_workspace(chat_id:&str)->String{format!("soc::{chat_id}")}

/// `chat_id` is about to disappear: drop the memory that thread wrote. A
/// customer thread's private notes belong to the CUSTOMER that thread spoke
/// for; the notes an owner answer left behind when no customer was resolved
/// are keyed by the thread itself. Both go with the thread.
/// The customer a support thread's private memory belongs to.
///
/// The PHONE identity (`customerRef`, the resolved `customers.id`) wins over the
/// raw platform id: the platform id changes when the same person writes from the
/// other channel, and a memory keyed on it would be orphaned by that switch.
pub fn customer_key(soc:&serde_json::Map<String,Value>)->Option<String>{
    let pick=|k:&str|soc.get(k).map(|v|v.as_i64().map(|n|n.to_string()).or_else(||v.as_str().map(str::to_owned)).unwrap_or_default()).filter(|v|!v.is_empty());
    pick("customerRef").or_else(||pick("customerId"))
}
pub fn forget_chat(r:&Path,chat_id:&str)->Result<(),String>{
    // The thread's own key first — it exists even when the row is already gone.
    let _=forget_workspace(r,&thread_workspace(chat_id))?;
    let Some(body)=crate::db::chat_body(r,chat_id,None,None).ok().flatten() else{return Ok(())};
    let soc=body.get("social");
    let bot=soc.and_then(|s|s.get("botId")).and_then(Value::as_str).unwrap_or_default();
    let customer=soc.and_then(Value::as_object).and_then(customer_key).unwrap_or_default();
    if bot.is_empty()||customer.is_empty(){return Ok(())}
    if let Some(business)=business_for_bot(r,bot)?{let _=forget_customer(r,&business,&customer)?;}
    Ok(())
}

/// Workspace-scoped notes die with the workspace.
pub fn forget_workspace(r:&Path,workspace:&str)->Result<usize,String>{
    crate::db::with_conn(r,|c|Ok(c.execute("DELETE FROM memories WHERE scope='workspace' AND owner_id=?1",[workspace])?))
}

/// Drop a whole business in one transaction: knowledge, customers, channels,
/// bot bindings and every private note. Returns true when something died.
pub fn delete_business(r:&Path,business:&str)->Result<bool,String>{
    crate::db::with_conn(r,|c|{
        let tx=c.unchecked_transaction()?;
        tx.execute("DELETE FROM business_knowledge WHERE business_id=?1",params![business])?;
        tx.execute("DELETE FROM memories WHERE business_id=?1",params![business])?;
        tx.execute("DELETE FROM customer_channels WHERE business_id=?1",params![business])?;
        tx.execute("DELETE FROM business_bots WHERE business_id=?1",params![business])?;
        let customers=tx.execute("DELETE FROM customers WHERE business_id=?1",params![business])?;
        let gone=tx.execute("DELETE FROM businesses WHERE id=?1",params![business])?==1;
        tx.commit()?;
        Ok(gone||customers>0)
    })
}

/// A bot was removed from the settings. The bot is only a CHANNEL: unbind it,
/// and delete the business once no bot serves it any more, so removing the
/// last bot really erases that business's knowledge and customers.
pub fn unbind_bot(r:&Path,bot:&str)->Result<Option<String>,String>{
    let Some(business)=business_for_bot(r,bot)? else{return Ok(None)};
    crate::db::with_conn(r,|c|{c.execute("DELETE FROM business_bots WHERE bot_id=?1",[bot])?;Ok(())})?;
    let left=crate::db::with_conn(r,|c|Ok(c.query_row("SELECT COUNT(*) FROM business_bots WHERE business_id=?1",[business.as_str()],|x|x.get::<_,i64>(0))?))?;
    if left==0{let _=delete_business(r,&business)?;}
    Ok(Some(business))
}

/// One-shot migration of the pre-SQLite JSONL note file. A row written for a
/// bot's shared scope (`soc::bot::<id>`) becomes that business's knowledge;
/// every other row becomes a private note of its old project key. The file is
/// renamed afterwards, so a second boot cannot import it twice.
/// The old file stored "Q: …\nA: …" pairs. Only the answer half is business
/// knowledge — the customer's question never is. A note with no answer half is
/// taken whole, so nothing is lost silently.
fn legacy_answer(text:&str)->String{
    let lines:Vec<&str>=text.lines().collect();
    match lines.iter().position(|l|l.trim_start().starts_with("A:")){
        Some(at)=>lines[at..].join("\n").trim().trim_start_matches("A:").trim().to_string(),
        None=>text.trim().to_string(),
    }
}
pub fn migrate_legacy(r:&Path,legacy:&Path)->Result<usize,String>{
    if !legacy.is_file(){return Ok(0)}
    let text=std::fs::read_to_string(legacy).map_err(|e|format!("legacy memory unreadable: {e}"))?;
    let mut moved=0usize;
    for line in text.lines(){
        let line=line.trim();if line.is_empty(){continue}
        let Ok(v)=serde_json::from_str::<Value>(line) else{continue};
        let content=v.get("content").and_then(Value::as_str).unwrap_or_default().trim().to_string();
        if content.is_empty(){continue}
        let kind=v.get("memory_type").and_then(Value::as_str).unwrap_or("long_term");
        let project=v.get("project_id").and_then(Value::as_str).unwrap_or_default().trim().to_string();
        let source=v.get("source").and_then(Value::as_str).unwrap_or("legacy");
        if let Some(bot)=project.strip_prefix("soc::bot::"){
            let business=format!("business:{bot}");
            if ensure_business(r,&business,&business).is_err(){continue}
            let _=bind_bot(r,&business,bot);
            // The customer's QUESTION is never business knowledge, and a note
            // that still names one customer is not either: it stays in the
            // renamed file instead of leaking into the shared base.
            let text=legacy_answer(&content);
            if text.is_empty()||answer_has_customer_data(&text,"","","",None){continue}
            if save_knowledge(r,&business,"fact",&text,"migrated").is_ok(){moved+=1}
        }else if !project.is_empty(){
            let mid=id_for_legacy(&content);
            let inserted=crate::db::with_conn(r,|c|Ok(c.execute("INSERT OR IGNORE INTO memories(id,scope,owner_id,memory_type,content,source,created_at,updated_at) VALUES(?1,'workspace',?2,?3,?4,?5,?6,?6)",params![mid,project,kind,content,source,now()])?));
            if inserted.unwrap_or(0)>0{moved+=1}
        }
    }
    let _=std::fs::rename(legacy,legacy.with_extension("jsonl.migrated"));
    Ok(moved)
}

/// One-shot import of the pre-SQLite note file at boot. Idempotent: the file
/// is renamed after a successful pass, so a second boot imports nothing.
pub fn migrate_legacy_data(r:&Path)->usize{
    let legacy=r.join("memory").join("memories.jsonl");
    match migrate_legacy(r,&legacy){Ok(n)=>n,Err(e)=>{eprintln!("[memory] legacy import skipped: {e}");0}}
}

/// Give every knowledge row that predates the configured embedding model a
/// vector, in small batches. Runs in the background: a provider hiccup skips
/// the row instead of failing boot, and keyword recall keeps working meanwhile.
pub async fn backfill_embeddings(r:&Path,target:&crate::llm::embeddings::EmbedTarget,model:&str)->usize{
    const BATCH:usize=8;
    let client=match reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).build(){Ok(c)=>c,Err(_)=>return 0};
    let mut done=0usize;
    loop{
        let rows=match unembedded_knowledge(r,BATCH){Ok(rows)=>rows,Err(_)=>break};
        if rows.is_empty(){break}
        for (id,content) in rows{
            match crate::llm::embeddings::embed_with(&client,target,model,&content).await{
                Ok(vector)=>{let _=set_knowledge_vector(r,&id,&vector,model);done+=1}
                // A failed embed is retried next boot, never written as empty.
                Err(_)=>return done,
            }
        }
    }
    done
}

/// Kick a background embedding pass for every row that still has no vector.
/// Called at boot and right after an explicit knowledge write, so a fresh row
/// is vector-searchable in the same session instead of waiting for a restart.
/// No configured `embeddingModel` means no work: keyword ranking stays in charge.
pub fn spawn_embedding_backfill(root:std::path::PathBuf){
    let desk=crate::db::current_user_id(&root);
    let settings=crate::store::merged_desk_settings(&root,&desk);
    let Some(model)=crate::llm::embeddings::model_from_settings(&settings) else{return};
    let Ok(target)=crate::telegram::turn::base_target(&settings,&serde_json::Value::Null) else{return};
    let providers=crate::telegram::turn::providers_map(&settings);
    let headers=crate::llm::custom_headers(&providers,&target.provider_id);
    let embed=crate::llm::embeddings::EmbedTarget{kind:target.kind,base_url:target.base_url,keys:target.keys,headers};
    tauri::async_runtime::spawn(async move{let _=backfill_embeddings(&root,&embed,&model).await;});
}

fn id_for_legacy(content:&str)->String{
    use std::hash::{Hash,Hasher};
    let mut h=std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut h);format!("legacy-{:016x}",h.finish())
}

/// Rows that still have no vector, oldest first — the lazy backfill's worklist.
pub fn unembedded_knowledge(r:&Path,limit:usize)->Result<Vec<(String,String)>,String>{
    crate::db::with_conn(r,|c|{
        let mut st=c.prepare("SELECT id,content FROM business_knowledge WHERE vector='' ORDER BY created_at LIMIT ?1")?;
        let rows=st.query_map([limit as i64],|x|Ok((x.get::<_,String>(0)?,x.get::<_,String>(1)?)))?;
        let mut out=Vec::new();for row in rows{out.push(row?)}Ok(out)
    })
}

/// Store a row's vector together with the model that produced it. Vectors from
/// different models are never compared, so the model tag travels with the row.
pub fn set_knowledge_vector(r:&Path,id:&str,vector:&[f32],model:&str)->Result<(),String>{
    let encoded=encode_vector(vector);
    crate::db::with_conn(r,|c|{c.execute("UPDATE business_knowledge SET vector=?1,embed_model=?2 WHERE id=?3",params![encoded,model,id])?;Ok(())})
}

/// Business knowledge ranked against a QUERY VECTOR of the same model; rows
/// embedded by another model (or not embedded yet) fall back to keyword score.
pub fn recall_knowledge(r:&Path,b:&str,q:&str,query_vector:Option<&(String,Vec<f32>)>,limit:usize)->Result<Vec<Value>,String>{
    let rows=crate::db::with_conn(r,|c|{
        let mut st=c.prepare("SELECT id,kind,content,source,created_at,vector,embed_model FROM business_knowledge WHERE business_id=?1 ORDER BY created_at DESC")?;
        let rows=st.query_map([b],|x|Ok(json!({"id":x.get::<_,String>(0)?,"kind":x.get::<_,String>(1)?,"content":x.get::<_,String>(2)?,"source":x.get::<_,String>(3)?,"created_at":x.get::<_,f64>(4)?,"vector":x.get::<_,String>(5)?,"embed_model":x.get::<_,String>(6)?})))?;
        let mut out=Vec::new();for row in rows{out.push(row?)}Ok(out)
    })?;
    let mut scored=Vec::new();
    for mut row in rows{
        let model=row.get("embed_model").and_then(Value::as_str).unwrap_or_default().to_string();
        let raw=row.get("vector").and_then(Value::as_str).unwrap_or_default();
        let n=match(query_vector,raw.is_empty()){
            (Some((qm,qv)),false) if qm==&model => crate::llm::embeddings::cosine(qv,&decode_vector(raw)).unwrap_or(0.0) as f64,
            // An EMPTY query is "show me the base" (the whole knowledge section
            // of a prompt), not "match nothing": every row qualifies.
            _ if q.trim().is_empty() => 1.0,
            _ => score(q,row.get("content").and_then(Value::as_str).unwrap_or_default()),
        };
        if n<=0.0{continue}
        if let Some(obj)=row.as_object_mut(){obj.remove("vector");obj.remove("embed_model");obj.insert("score".into(),json!(n));obj.insert("source_type".into(),json!("knowledge"));}
        scored.push(row);
    }
    scored.sort_by(|a,b|b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)));
    scored.truncate(limit.max(1));
    Ok(scored)
}

fn encode_vector(v:&[f32])->String{
    v.iter().map(|x|x.to_bits().to_string()).collect::<Vec<_>>().join(",")
}

fn decode_vector(s:&str)->Vec<f32>{
    s.split(',').filter_map(|p|p.parse::<u32>().ok()).map(f32::from_bits).collect()
}

fn score(q:&str,text:&str)->f64{let query=q.to_lowercase();let terms=query.split_whitespace().collect::<Vec<_>>();if terms.is_empty(){return 0.0}let t=text.to_lowercase();let hits=terms.iter().filter(|w|t.contains(**w)).count();hits as f64/terms.len() as f64}
