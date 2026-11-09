//! The generated manual pages (`docs/manual/devices/`, `docs/manual/mcp/`) match the code: the
//! generator itself (`docs/tools/docgen`) runs here, so `cargo test --workspace` fails when a
//! device, preset or MCP tool changed without regenerating the pages.

#[path = "../../../docs/tools/docgen/src/main.rs"]
#[allow(dead_code)]
mod docgen;

use std::path::Path;

#[test]
fn generated_reference_pages_are_up_to_date() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let pages = docgen::generate();
    assert!(
        pages.len() > 100,
        "the generator wrote only {} pages",
        pages.len()
    );
    let out_of_date = docgen::sync(&root, &pages, false);
    assert!(
        out_of_date.is_empty(),
        "generated docs are out of date:\n  {}\nRegenerate them with `cargo run --manifest-path docs/tools/docgen/Cargo.toml` and commit the result.",
        out_of_date.join("\n  ")
    );
}
