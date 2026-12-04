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
            let after = &text[at + key.len()..];
            // A single digit glued to the keyword after punctuation is already
            // an identifier: «Invoice #7».
            if after
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '#' | ':' | '.' | '-'))
                .chars()
                .next()
                .is_some_and(is_digit_shape)
            {
                return true;
            }
            // The number is not always adjacent: «سفارش من ۱۲۳» and «سفارش شما با
            // کد ۱۲۳» put words in between, and the adjacency-only rule read them
            // as general knowledge — so a customer's order code was published to
            // every other thread. Two digits inside a short window is an
            // identifier, not a price.
            let mut run = 0usize;
            for c in after.chars().take(30) {
                if is_digit_shape(c) {
                    run += 1;
                    if run >= 2 {
                        return true;
                    }
                } else {
                    run = 0;
                }
            }
            false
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
        let mut all=Vec::new();for row in rows{let mut v=row?;let n=score_plain(q,v["content"].as_str().unwrap_or(""));if n>0.0{v["score"]=json!(n);all.push(v)}}
        all.sort_by(|a,b|b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)));
        all.truncate(limit.max(1));Ok(all)
    })
}
pub fn delete(r:&Path,mid:&str,s:&Scope)->Result<bool,String>{
    let(sc,b,o)=s.parts();crate::db::with_conn(r,|c|Ok(c.execute("DELETE FROM memories WHERE id=?1 AND scope=?2 AND business_id=?3 AND owner_id=?4",params![mid,sc,b,o])?==1))
}
/// Auto-recall: the notes of `scope` that the REQUEST ITSELF matches.
///
/// Reading memory used to depend on the model choosing `search_memory` — a
/// round trip it almost never spent (traced: six saves, one search in owner
/// chats). This ranks the scope's notes against the user's own words so the
/// caller can inject the hits BEFORE the first model call: no round trip, and
/// a prompt that shares nothing with a note surfaces nothing. Terms are
/// Unicode word runs of 4+ characters — long enough to skip the glue words of
/// English and Persian, wide enough for both — matched as substrings, the same
/// rule [`search`] ranks by.
pub fn auto_recall(r:&Path,q:&str,s:&Scope,limit:usize)->Result<Vec<Value>,String>{
    /// A note must share this many DISTINCT terms with the prompt to surface.
    /// One shared word is noise (every note naming "docker" would ride along
    /// on any docker question); two is the smallest set that says "about the
    /// same thing". A LONG prompt needs three: the more eligible terms a
    /// message carries, the likelier two of them are coincidence, and a
    /// false-positive block is token spend on memory the turn did not need.
    const MIN_MATCH:usize=2;
    /// Prompt length (in eligible terms) past which the bar rises to three.
    const LONG_PROMPT_TERMS:usize=12;
    let mut terms:Vec<String>=Vec::new();
    for word in q.split(|c:char|!c.is_alphanumeric()){
        let word=word.to_lowercase();
        if word.chars().count()>=4&&!terms.contains(&word){terms.push(word.clone())}
        if terms.len()>=48{break}
    }
    let min_match=if terms.len()>LONG_PROMPT_TERMS{MIN_MATCH+1}else{MIN_MATCH};
    if terms.len()<min_match{return Ok(Vec::new())}
    let (scope,b,o)=s.parts();
    crate::db::with_conn(r,|c|{
        let mut st=c.prepare("SELECT id,memory_type,content,source,created_at FROM memories WHERE scope=?1 AND business_id=?2 AND owner_id=?3 AND (expires_at IS NULL OR expires_at > ?4)")?;
        let rows=st.query_map(params![scope,b,o,now()],|x|Ok(json!({"id":x.get::<_,String>(0)?,"kind":x.get::<_,String>(1)?,"content":x.get::<_,String>(2)?,"source":x.get::<_,String>(3)?,"created_at":x.get::<_,f64>(4)?})))?;
        let mut all=Vec::new();
        for row in rows{
            let mut v=row?;
            let text=v["content"].as_str().unwrap_or("").to_lowercase();
            let hits=terms.iter().filter(|w|text.contains(w.as_str())).count();
            if hits<min_match{continue}
            v["score"]=json!(hits);
            all.push(v);
        }
        // Most shared terms first; equally-matching notes break to the newer
        // one, the same recency a human would reach for.
        all.sort_by(|a,b|b["score"].as_f64().unwrap_or(0.0).total_cmp(&a["score"].as_f64().unwrap_or(0.0)).then(b["created_at"].as_f64().unwrap_or(0.0).total_cmp(&a["created_at"].as_f64().unwrap_or(0.0))));
        all.truncate(limit.max(1));Ok(all)
    })
}
#[cfg(test)]
pub fn trim_for_test(r:&Path,s:&Scope,cap:usize)->Result<(),String>{
    let(sc,b,o)=s.parts();crate::db::with_conn(r,|c|{c.execute("DELETE FROM memories WHERE id IN (SELECT id FROM memories WHERE scope=?1 AND business_id=?2 AND owner_id=?3 ORDER BY created_at DESC LIMIT -1 OFFSET ?4)",params![sc,b,o,cap])?;Ok(())})
}
pub fn save_knowledge(r:&Path,b:&str,k:&str,text:&str,source:&str)->Result<String,String>{
    let t=trim_content(text);if t.is_empty(){return Err("knowledge text is empty".into())}
    let k=if ["policy","qa","fact"].contains(&k){k}else{"fact"};let mid=id();let ts=now();
    // Same answer, one row. The caller's duplicate check was a SELECT before an
    // INSERT, so two turns finishing the same answer at once both passed it and
    // the base grew a second identical row — the reported «چیزای تکراری».
    crate::db::with_conn(r,|c|{c.execute("INSERT INTO business_knowledge(id,business_id,kind,content,source,created_at,updated_at) SELECT ?1,?2,?3,?4,?5,?6,?6 WHERE NOT EXISTS (SELECT 1 FROM business_knowledge WHERE business_id=?2 AND content=?4)",params![mid,b,k,t,source,ts])?;Ok(())})?;Ok(mid)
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

/// Is this answer about ONE customer? Identifiers and numbered references only.
///
/// `answer_has_customer_data` also flags generic second person («شما», "you"),
/// which is the right gate for a tool that writes shared knowledge on request,
/// but the wrong one for the owner's teaching loop: every Persian answer
/// addresses the reader as «شما», so the stricter rule filed ALL of them as
/// private notes and the shared base stayed empty — the agent then re-asked the
/// owner a question he had already answered.
pub fn answer_names_one_customer(answer:&str,name:&str,username:&str,phone:&str,customer_id:Option<&str>)->bool{
    let text=answer.to_lowercase();
    let mut identifiers=vec![name,username,phone];if let Some(id)=customer_id{identifiers.push(id);}
    for value in identifiers{
        let value=value.trim().trim_start_matches('@').to_lowercase();
        if value.len()>=3&&text.contains(&value){return true}
    }
    let phone_digits=fold_digits(phone);if phone_digits.len()>=7&&fold_digits(answer).contains(&phone_digits){return true}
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
    recall_knowledge_with_synonyms(r,b,q,query_vector,limit,&[])
}

/// `recall_knowledge` plus the shop's interchangeable-word groups. A second
/// entry point rather than an extra argument everywhere, so the duplicate check
/// and the existing tests keep calling the plain form.
pub fn recall_knowledge_with_synonyms(
    r:&Path,
    b:&str,
    q:&str,
    query_vector:Option<&(String,Vec<f32>)>,
    limit:usize,
    synonyms:&[Vec<String>],
)->Result<Vec<Value>,String>{
    let rows=crate::db::with_conn(r,|c|{
        let mut st=c.prepare("SELECT id,kind,content,source,created_at,vector,embed_model FROM business_knowledge WHERE business_id=?1 ORDER BY created_at DESC")?;
        let rows=st.query_map([b],|x|Ok(json!({"id":x.get::<_,String>(0)?,"kind":x.get::<_,String>(1)?,"content":x.get::<_,String>(2)?,"source":x.get::<_,String>(3)?,"created_at":x.get::<_,f64>(4)?,"vector":x.get::<_,String>(5)?,"embed_model":x.get::<_,String>(6)?})))?;
        let mut out=Vec::new();for row in rows{out.push(row?)}Ok(out)
    })?;
    let groups=query_groups(q,synonyms);
    // A POLLUTED base is not repaired by fixing the writer alone: rows our own
    // deferral notices and owner instructions already wrote still ship to the
    // next customer's model unless they are dropped here too.
    let kept:Vec<usize>=(0..rows.len())
        .filter(|i|{
            let text=rows[*i].get("content").and_then(Value::as_str).unwrap_or_default();
            !is_our_notice(r,text)&&!is_owner_instruction(r,text)
        })
        .collect();
    // Folded ONCE: the token score, the document frequencies and the trigrams
    // all read this same string, so a 200-row base folds 200 times, not 600.
    let folded_all:Vec<String>=rows.iter().map(|row|fold_letters(row.get("content").and_then(Value::as_str).unwrap_or_default())).collect();
    let folded:Vec<String>=kept.iter().map(|i|folded_all[*i].clone()).collect();
    let rows:Vec<Value>=kept.iter().map(|i|rows[*i].clone()).collect();
    let total=rows.len();
    let df=term_df(&groups,&folded);
    let query_folded=fold_letters(q);
    let mut seen=std::collections::HashSet::new();
    let mut scored=Vec::new();
    for (i,mut row) in rows.into_iter().enumerate(){
        // Two rows with the same folded text are one fact: the base grew
        // duplicates because the duplicate check ran before the insert.
        if !seen.insert(folded[i].clone()){continue}
        let model=row.get("embed_model").and_then(Value::as_str).unwrap_or_default().to_string();
        let raw=row.get("vector").and_then(Value::as_str).unwrap_or_default();
        let n=match(query_vector,raw.is_empty()){
            (Some((qm,qv)),false) if qm==&model => crate::llm::embeddings::cosine(qv,&decode_vector(raw)).unwrap_or(0.0) as f64,
            // An EMPTY query is "show me the base" (the whole knowledge section
            // of a prompt), not "match nothing": every row qualifies.
            _ if q.trim().is_empty() => 1.0,
            _ => {
                // A row that matched NOTHING scores zero on its own; no flat
                // cutoff rides on top. The 0.25 floor dropped answers the base
                // already held — a row matching one of four concepts (or only
                // through the capped trigram rescue) scored below it and the
                // agent re-asked the owner a question he had answered.
                score(&groups,&query_folded,&folded[i],&df,total)
            }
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

/// Fold the letter variants a Persian speaker types interchangeably, drop the
/// zero-width marks, and turn punctuation into spaces.
///
/// `score` compared RAW lowercased text, so «چنده» and «چند‌ه» (ZWNJ) and
/// «علي»/«علی» were different words: the row scored ZERO and `recall_knowledge`
/// dropped it, so the agent escalated a question the base had already answered.
fn fold_letters(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            '\u{200c}' | '\u{200e}' | '\u{200f}' | '\u{feff}' => None,
            '\u{064a}' | '\u{0649}' => Some('\u{06cc}'),
            '\u{0643}' => Some('\u{06a9}'),
            '\u{0629}' => Some('\u{0647}'),
            '\u{0622}' | '\u{0623}' | '\u{0625}' => Some('\u{0627}'),
            c if c.is_alphanumeric() => Some(c),
            _ => Some(' '),
        })
        .collect()
}

/// What keeps an unrelated row out is the corpus itself, not a constant: a word
/// most rows carry is weighted to zero by `too_common`, so a row sharing only
/// such a word scores zero. A flat minimum on top of that was a regression — it
/// also dropped genuine answers whose wording merely overlapped less.

/// The synonym table, relative to the app data root. Seeded from the shipped
/// template on first use and then owned by the shop: its wording is DATA, so it
/// changes without a rebuild.
const SYNONYMS_FILE: &str = "knowledge-synonyms.json";

/// Starting point for `SYNONYMS_FILE`, copied into the data root only when the
/// file is missing. Never read again afterwards, so an app update cannot
/// overwrite the shop's own wording.
const SYNONYMS_TEMPLATE: &str = include_str!("../data/knowledge-synonyms.json");

/// The folded form for a caller comparing two strings it did not write (the
/// knowledge section's block ranking): a zero-width compound, an Arabic letter
/// variant or a stray comma must not be what decides a match.
pub fn fold_for_match(s:&str)->String{ fold_letters(s) }

/// A word folded and squeezed to one token, so a zero-width compound matches
/// the form the shop typed.
fn fold_word(w:&str)->String{
    fold_letters(w).split_whitespace().collect::<String>()
}

fn groups_from_json(raw:&str)->Vec<Vec<String>>{
    let Ok(doc)=serde_json::from_str::<Value>(raw) else{return Vec::new()};
    let Some(rows)=doc.get("groups").and_then(Value::as_array) else{return Vec::new()};
    rows.iter().filter_map(group_from_value).collect()
}

fn group_from_value(row:&Value)->Option<Vec<String>>{
    let words:Vec<String>=row.as_array()?.iter().filter_map(Value::as_str).map(fold_word).filter(|w|!w.is_empty()).collect();
    (words.len()>=2).then_some(words)
}

/// The shop's interchangeable-word groups, read from `knowledge-synonyms.json` in
/// the data root. The shipped template seeds that file once; after that the file
/// IS the table, so the wording changes without a rebuild. No file and no
/// groups simply means no bridging — plain keyword scoring still works.
///
/// Persian compounds do not stem, so «چنده» and «قیمت» share no root any scorer
/// could derive. That is a LANGUAGE resource, not shop data and not a code
/// constant: it belongs in data, where the shop owns it.
pub fn synonym_groups(data_root:&Path)->Vec<Vec<String>>{
    let path=data_root.join(SYNONYMS_FILE);
    if !path.exists(){
        let _=std::fs::create_dir_all(data_root);
        let _=std::fs::write(&path,SYNONYMS_TEMPLATE);
    }
    std::fs::read_to_string(&path).map(|raw|groups_from_json(&raw)).unwrap_or_default()
}

/// Phrases that mark a message as ONE OF OUR OWN deferral notices instead of an
/// answer the shop taught. Seeded once into the data root, then owned by the
/// shop — same rule as the synonym table.
const NOTICES_FILE: &str = "knowledge-notices.json";
const NOTICES_TEMPLATE: &str = include_str!("../data/knowledge-notices.json");

fn notice_markers(data_root: &Path, key: &str) -> Vec<String> {
    let path = data_root.join(NOTICES_FILE);
    if !path.exists() {
        let _ = std::fs::create_dir_all(data_root);
        let _ = std::fs::write(&path, NOTICES_TEMPLATE);
    }
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    doc.get(key)
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(Value::as_str)
                .map(squeeze)
                .filter(|m| !m.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Folded and whitespace-free: our notices are re-wrapped and re-spelled by the
/// model, so `contains` on raw text missed every paraphrase.
fn squeeze(s: &str) -> String {
    fold_letters(s).split_whitespace().collect()
}

/// Is `text` one of our own deferral notices, in ANY wording?
///
/// The constants are compared exactly elsewhere; this catches the model
/// PARAPHRASING them, which is what actually reached the base:
/// «قیمت مداد را یادداشت کردم و به صاحب کسب‌وکار فرستادم…» was stored as the
/// shop's answer to a price question and recited to the next customer.
pub fn is_our_notice(data_root: &Path, text: &str) -> bool {
    let folded = squeeze(text);
    if folded.is_empty() {
        return false;
    }
    notice_markers(data_root, "deferral_markers")
        .iter()
        .any(|marker| folded.contains(marker.as_str()))
}

/// Is `text` the OWNER talking TO the agent — «بهش بگو قیمتو» — rather than the
/// customer asking something?
///
/// The app records the owner's reply with role `user`, so `last_customer_question`
/// read «بهش بگو» as the customer's question and taught it to the base as the
/// KEY of a learned pair. Every later recall then matched that instruction.
pub fn is_owner_instruction(data_root: &Path, text: &str) -> bool {
    let folded = squeeze(text);
    if folded.is_empty() {
        return false;
    }
    notice_markers(data_root, "owner_instruction_markers")
        .iter()
        .any(|marker| folded.contains(marker.as_str()))
}

/// One entry per query word, carrying every interchangeable form of it.
///
/// A group also answers to an INFLECTED form: Persian glues its suffixes on
/// («تعرفه‌اش»), so an exact word match alone left the customer's word outside
/// the group. Only forms of four characters or more may bridge, which keeps a
/// short word from swallowing a longer one.
fn query_groups(q:&str,synonyms:&[Vec<String>])->Vec<Vec<String>>{
    fold_letters(q)
        .split_whitespace()
        .filter(|w|w.chars().count()>=2)
        .map(|w|{
            let mut alts=vec![w.to_string()];
            for group in synonyms{
                if group.iter().any(|g|bridges(g,w)){alts.extend(group.iter().cloned())}
            }
            alts.sort();
            alts.dedup();
            alts
        })
        .collect()
}

/// Whether a group word and a query word are the same word, allowing the
/// suffix Persian attaches to it.
fn bridges(group_word:&str,query_word:&str)->bool{
    const MIN_BRIDGE:usize=4;
    if group_word==query_word{return true}
    if group_word.chars().count()<MIN_BRIDGE||query_word.chars().count()<MIN_BRIDGE{return false}
    query_word.starts_with(group_word)||group_word.starts_with(query_word)
}

/// Match one term inside folded text. A SHORT word matches a whole word only —
/// `contains` let the three-letter «است» hit «استان» and score a row that never
/// mentioned it. A LONG word may match inside a compound («ارسالی» ⊃ «ارسال»),
/// which is how Persian attaches its suffixes.
fn term_hit(term:&str,text:&str)->bool{
    if term.chars().count()>=4{return text.contains(term)}
    text.split(|c:char|!c.is_alphanumeric()).any(|w|w==term)
}

fn term_df(groups:&[Vec<String>],folded:&[String])->std::collections::HashMap<String,usize>{
    let mut df=std::collections::HashMap::new();
    for group in groups{
        for term in group{
            let n=folded.iter().filter(|t|term_hit(term,t)).count();
            df.insert(term.clone(),n);
        }
    }
    df
}

/// Inverse document frequency: a word every row contains carries almost no
/// signal, a word one row contains carries the answer.
fn idf(df:usize,total:usize)->f64{
    (1.0+total.max(1) as f64/(1.0+df as f64)).ln()
}

/// A word sitting in most of the base cannot identify a row. Measured from the
/// corpus itself, so no hand-written stop-word list is needed; the `total>=8`
/// floor keeps a small base from being gutted.
fn too_common(df:usize,total:usize)->bool{
    total>=8 && df*10>=total*7
}

/// How informative this query word is: the rarity of its rarest form the base
/// actually contains. Zero when every form is common — such a word must not
/// count as evidence in either the numerator or the denominator.
fn group_idf(group:&[String],df:&std::collections::HashMap<String,usize>,total:usize)->f64{
    let Some(rarest)=group.iter().filter_map(|t|df.get(t).copied()).filter(|n|*n>0).min() else{return 0.0};
    if too_common(rarest,total){return 0.0}
    idf(rarest,total)
}

fn trigrams(text:&str)->std::collections::HashSet<[char;3]>{
    let chars:Vec<char>=text.chars().filter(|c|c.is_alphanumeric()).collect();
    chars.windows(3).map(|w|[w[0],w[1],w[2]]).collect()
}

/// How much of the QUERY's character shape is present in the row. Catches the
/// suffix and spelling drift a whole-word match misses, without a stemmer.
fn trigram_recall(query:&str,text:&str)->f64{
    let a=trigrams(query);
    // Two shared trigrams is the floor: one is coincidence in Persian, where
    // «است» and «انه» end half the words in the language.
    if a.len()<4{return 0.0}
    let b=trigrams(text);
    let shared=a.intersection(&b).count();
    if shared<2{return 0.0}
    shared as f64/a.len() as f64
}

/// IDF-weighted coverage of the query's concepts, with a capped trigram rescue
/// for wording the shop never used verbatim.
/// Score one text against a query with NO corpus and NO synonyms — the plain
/// relative-overlap form `search` needs, where the caller ranks rows one by one.
fn score_plain(q:&str,text:&str)->f64{
    let groups=query_groups(q,&[]);
    let folded=fold_letters(text);
    let df=term_df(&groups,std::slice::from_ref(&folded));
    score(&groups,&fold_letters(q),&folded,&df,1)
}

fn score(groups:&[Vec<String>],query:&str,text:&str,df:&std::collections::HashMap<String,usize>,total:usize)->f64{
    if groups.is_empty(){return 0.0}
    let mut got=0.0;
    let mut all=0.0;
    for group in groups{
        let weight=group_idf(group,df,total);
        if weight<=0.0{continue}
        all+=weight;
        if group.iter().any(|t|term_hit(t,text)){got+=weight}
    }
    let coverage=if all>0.0{got/all}else{0.0};
    // The trigram signal is capped so it can never outrank a genuine whole-word
    // hit on its own, and it never lifts an unrelated question over the bar.
    coverage.max(0.6*trigram_recall(query,text)).min(1.0)
}
