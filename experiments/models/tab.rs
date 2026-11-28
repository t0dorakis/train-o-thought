// Compile directly with rustc; reuse production shaping without starting the engine.
#[path = "../../engine-rs/src/prompt.rs"]
mod prompt;

use std::io::{self, Read};

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    match args.as_slice() {
        [_, mode, draft] if mode == "prompt" => print!("{}", prompt::base_prompt("", draft)),
        [_, mode, draft, hit_limit] if mode == "shape" => {
            let mut raw = String::new();
            io::stdin().read_to_string(&mut raw)?;
            print!("{}", prompt::shape(&raw, draft, 1, hit_limit == "true"));
        }
        _ => panic!("usage: tab prompt DRAFT | tab shape DRAFT HIT_LIMIT < raw.txt"),
    }
    Ok(())
}
