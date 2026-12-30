use exile_platform::instance::single_instance;

#[cfg(windows)]
#[test]
fn second_instance_refused_until_drop() {
    let name = format!("Local\\Exile-GPUI-test-{}", std::process::id());
    let g = single_instance(&name).unwrap().expect("first");
    assert!(single_instance(&name).unwrap().is_none());
    drop(g);
    assert!(single_instance(&name).unwrap().is_some());
}

#[cfg(not(windows))]
#[test]
fn instance_lock_is_unsupported() {
    assert!(
        matches!(single_instance("test"), Err(e) if e.kind() == std::io::ErrorKind::Unsupported)
    );
}
