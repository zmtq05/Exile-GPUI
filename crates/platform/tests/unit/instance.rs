use exile_platform::instance::single_instance;

#[test]
fn second_instance_refused_until_drop() {
    let name = format!("Local\\Exile-GPUI-test-{}", std::process::id());
    let g = single_instance(&name).unwrap().expect("first");
    assert!(single_instance(&name).unwrap().is_none());
    drop(g);
    assert!(single_instance(&name).unwrap().is_some());
}
