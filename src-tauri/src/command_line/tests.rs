use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn both_flag_spellings_carry_the_value() {
    let o = Options::parse(&args(&["--hub", "http://h:8787", "--code=AB12CD34", "--name", "mac"]) );
    assert_eq!(o.get("hub").as_deref(), Some("http://h:8787"));
    assert_eq!(o.get("code").as_deref(), Some("AB12CD34"));
    assert_eq!(o.get("name").as_deref(), Some("mac"));
    assert!(o.get("missing").is_none());
}

#[test]
fn a_nameless_flag_does_not_swallow_the_next_flag() {
    let o = Options::parse(&args(&["--help", "--hub", "http://h:8787"]));
    assert!(o.has("help"));
    assert_eq!(o.get("hub").as_deref(), Some("http://h:8787"));
}

#[test]
fn a_hostname_becomes_a_name_the_hub_accepts() {
    assert_eq!(node_name("Saman's MacBook.local"), "saman-s-macbook");
    assert_eq!(node_name("  GPU-BOX  "), "gpu-box");
    assert_eq!(node_name("///"), "node");
    assert_eq!(node_name(&"x".repeat(80)).chars().count(), 64);
}
