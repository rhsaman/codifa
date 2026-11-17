//! Compatibility facade for the SQLite-backed scoped memory store.
use serde_json::{json,Value};
use std::path::{Path,PathBuf};
fn root()->PathBuf{crate::state::current_data_root().or_else(||std::env::var_os("CODER_DATA_DIR").map(PathBuf::from)).unwrap_or_else(||PathBuf::from("."))}
pub fn workspace_scope(s:&str)->crate::memory_store::Scope{crate::memory_store::Scope::Workspace{workspace_id:s.into()}}
fn ws(s:&str)->crate::memory_store::Scope{workspace_scope(s)}
pub fn add(content:&str,kind:&str,project:&str)->Value{add_scoped(&root(),content,kind,&ws(project),"agent").unwrap_or_else(|e|json!({"error":e}))}
pub fn add_scoped(r:&Path,text:&str,kind:&str,s:&crate::memory_store::Scope,source:&str)->Result<Value,String>{crate::memory_store::add(r,text,kind,s,source)}
pub fn search(q:&str,project:&str,limit:usize)->Vec<Value>{crate::memory_store::search(&root(),q,&ws(project),limit).unwrap_or_default()}
#[cfg(test)]
pub fn search_scoped(r:&Path,q:&str,s:&crate::memory_store::Scope,limit:usize)->Result<Vec<Value>,String>{crate::memory_store::search(r,q,s,limit)}
pub fn delete_scoped_compat(id:&str,project:&str)->bool{delete_scoped(&root(),id,&ws(project)).unwrap_or(false)}
pub fn delete_scoped(r:&Path,id:&str,s:&crate::memory_store::Scope)->Result<bool,String>{crate::memory_store::delete(r,id,s)}
#[cfg(test)]#[path="memory/tests.rs"]pub(crate) mod tests;
