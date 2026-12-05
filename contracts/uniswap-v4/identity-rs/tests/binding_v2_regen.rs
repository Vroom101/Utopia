// The committed V2 vector file must be byte-identical to the generator output.

#[allow(dead_code)]
mod generator {
    include!("../examples/gen_binding_v2_vectors.rs");
}

#[test]
fn committed_v2_vectors_are_byte_identical_to_the_generator() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../test/vectors/binding_v2_vectors.json");
    let committed = std::fs::read(path).expect("binding_v2_vectors.json");
    assert_eq!(committed, generator::document().into_bytes(), "regenerate with examples/gen_binding_v2_vectors.rs");
}
