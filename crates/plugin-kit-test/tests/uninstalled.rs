//! Separate test binary, deliberately missing the global allocator.
#[test]
#[should_panic(expected = "install CountingAlloc")]
fn missing_allocator_cannot_give_a_false_pass() {
    plugin_kit_test::assert_no_alloc(|| ());
}
