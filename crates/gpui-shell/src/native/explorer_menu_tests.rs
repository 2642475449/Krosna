use crate::explorer_context_menu::{
    explorer_context_menu_enabled, set_explorer_context_menu_enabled,
};
use windows_registry::CURRENT_USER;

// RegOverridePredefKey 对进程内所有线程生效，只能在独立测试进程中使用。
#[test]
#[ignore = "uses a temporary HKCU subtree in a separate process"]
fn explorer_menu_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    const CHILD: &str = "KROSNA_EXPLORER_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let path = format!(r"Software\KrosnaMenuTest-{}", crate::model::new_uuid());
        let root = CURRENT_USER.create(&path)?;
        root.create("Marker")?.set_string("TestRoot", &path)?;
        drop(root);
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "explorer_menu_tests::explorer_menu_round_trip",
            ])
            .env(CHILD, &path)
            .status();
        CURRENT_USER.remove_tree(&path)?;
        assert!(result?.success());
        return Ok(());
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOverridePredefKey(key: *mut std::ffi::c_void, new_key: *mut std::ffi::c_void) -> i32;
    }
    let path = std::env::var(CHILD)?;
    assert!(path.starts_with(r"Software\KrosnaMenuTest-"));
    let root = CURRENT_USER.create(&path)?;
    // 两个句柄都在整个子进程测试期间保持有效，重定向失败时绝不执行注册。
    assert_eq!(
        unsafe { RegOverridePredefKey(CURRENT_USER.as_raw(), root.as_raw()) },
        0
    );
    assert_eq!(CURRENT_USER.open("Marker")?.get_string("TestRoot")?, path);
    assert!(!explorer_context_menu_enabled()?);
    set_explorer_context_menu_enabled(true)?;
    assert!(explorer_context_menu_enabled()?);
    for (location, arg) in [("Directory", "%1"), (r"Directory\Background", "%V")] {
        let key = root.open(format!(
            r"Software\Classes\{location}\shell\Krosna.OpenFolder\command"
        ))?;
        assert_eq!(
            key.get_string("")?,
            format!("\"{}\" \"{arg}\"", std::env::current_exe()?.display())
        );
    }
    set_explorer_context_menu_enabled(false)?;
    assert!(!explorer_context_menu_enabled()?);
    for location in ["Directory", r"Directory\Background"] {
        let key = format!(r"Software\Classes\{location}\shell\Krosna.OpenFolder");
        assert_eq!(
            root.open(key).err().expect("removed").code().0 as u32,
            0x80070002
        );
    }
    assert_eq!(
        root.open(r"Software\Krosna")?
            .get_string("ExplorerContextMenuEnabled")?,
        "0"
    );
    Ok(())
}
