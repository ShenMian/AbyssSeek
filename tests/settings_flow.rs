use nsh_core::prelude::{point, px};
use nsh_testing::DragOptions;

mod support;

use support::desktop::{FIVE_SECONDS, start_desktop as start};

#[test]
fn edits_theme_language_voice_and_location() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: this test binary runs a single test, so no other thread reads the environment.
    unsafe {
        std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
    }
    let mut app = start();
    app.wait_for("How can I help you?")?;
    app.wait_for("id:api-origin-input")?;
    app.press("label:Close")?;
    app.wait_for_gone("id:api-origin-input", FIVE_SECONDS)?;
    app.press("role:button[Settings]")?;
    app.wait_for("Voice")?;

    app.press("text:Light")?;
    app.press("label:Language")?;
    app.wait_for("简体中文")?;
    app.press("text:简体中文")?;
    app.wait_for("通用设置")?;
    app.wait_for("朗读音色")?;

    app.press("text:请选择国家或地区")?;
    app.wait_for("AD")?;
    app.press("text:AD")?;

    app.press("text:海星")?;
    app.wait_for("暗潮")?;
    app.press("text:暗潮")?;
    app.wait_for("暗潮")?;

    app.press("text:字体")?;
    app.wait_for("字体大小")?;
    app.wait_for("预览字体大小")?;
    app.wait_for("id:font-size-slider")?;
    app.wait_for("id:font-size-percent")?;
    app.wait_for("100%")?;
    app.wait_for("界面字体")?;
    app.wait_for("id:ui-font-input")?;
    app.type_text("id:ui-font-input", "Custom UI Font Test")?;
    app.press_key("enter")?;
    app.wait_for("id:code-font-input")?;
    app.type_text("id:code-font-input", "Custom Code Font Test")?;
    app.press_key("enter")?;

    app.press("label:关闭")?;
    app.wait_for("开启新对话")?;
    app.wait_for("请输入消息")?;
    app.press("设置")?;
    app.wait_for("通用设置")?;
    app.wait_for("朗读音色")?;
    app.wait_for("暗潮")?;

    app.press("text:字体")?;
    app.wait_for("id:font-size-slider")?;
    app.drag(
        "label:字体大小",
        point(px(400.0), px(0.0)),
        DragOptions::default(),
    )?;
    app.wait_for("160%")?;
    app.press("label:关闭")?;
    app.wait_for("开启新对话")?;

    std::thread::sleep(std::time::Duration::from_millis(200));
    drop(app);
    let mut app = start();
    app.wait_for("开启新对话")?;
    app.wait_for("数据管理")?;
    app.press("text:字体")?;
    app.wait_for("160%")?;
    app.wait_for("Custom UI Font Test")?;
    app.wait_for("Custom Code Font Test")?;
    app.press("label:跟随系统")?;
    app.wait_for("100%")?;
    app.press("text:通用设置")?;
    app.wait_for("暗潮")?;
    app.press("label:关闭")?;
    app.wait_for("开启新对话")?;
    Ok(())
}
