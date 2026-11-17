/// One-off probe: run the real `screen::windows()` path (CoreGraphics first,
/// System Events fallback) outside the GUI app and print what it sees.
fn main() {
    match codifa::screen::windows() {
        Ok(w) if w.is_empty() => println!("windows(): EMPTY"),
        Ok(w) => {
            println!("windows(): {} visible window(s)", w.len());
            for x in w.iter().take(25) {
                println!("  \"{}\" — {} at ({:.0},{:.0}) {:.0}x{:.0}", x.title, x.app, x.x, x.y, x.width, x.height);
            }
        }
        Err(e) => println!("windows() error: {e}"),
    }
    println!("---");
    println!("{}", codifa::screen::window_diagnostics());
}
