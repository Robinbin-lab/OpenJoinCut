//! macOS menu commands route through the same frontend actions as toolbar buttons.
#[cfg(target_os = "macos")]
pub fn install(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{MenuBuilder, MenuItem, PredefinedMenuItem as Native, SubmenuBuilder};
    let action = |id: &str, label: &str, shortcut: Option<&str>| {
        MenuItem::with_id(app, id, label, true, shortcut)
    };
    let application = SubmenuBuilder::new(app, "OpenJoinCut")
        .item(&action("ob.about", "关于 OpenJoinCut", None)?)
        .separator()
        .item(&action("ob.settings", "设置…", Some("Cmd+,"))?)
        .separator()
        .item(&Native::hide(app, Some("隐藏 OpenJoinCut"))?)
        .item(&Native::hide_others(app, Some("隐藏其他应用"))?)
        .item(&Native::show_all(app, Some("显示全部"))?)
        .separator()
        .item(&Native::quit(app, Some("退出 OpenJoinCut"))?)
        .build()?;
    let file = SubmenuBuilder::new(app, "文件")
        .item(&action("ob.project.new", "新建工程", Some("Cmd+N"))?)
        .item(&action("ob.project.open", "打开工程…", Some("Cmd+Shift+O"))?)
        .item(&action("ob.project.recent", "最近工程与恢复副本…", None)?)
        .item(&action("ob.project.save", "保存工程", Some("Cmd+S"))?)
        .item(&action("ob.project.saveas", "工程另存为…", Some("Cmd+Alt+S"))?)
        .separator()
        .item(&action("ob.open", "添加视频…", Some("Cmd+O"))?)
        .item(&action("ob.export", "导出视频…", Some("Cmd+Enter"))?)
        .item(&action("ob.snapshot", "保存当前画面", Some("Cmd+Shift+S"))?)
        .separator()
        .item(&action("ob.clear", "关闭所有素材", Some("Cmd+Shift+W"))?)
        .item(&Native::close_window(app, Some("关闭窗口"))?)
        .build()?;
    let edit = SubmenuBuilder::new(app, "编辑")
        .item(&action("ob.undo", "撤销编辑", Some("Cmd+Z"))?)
        .item(&action("ob.redo", "重做编辑", Some("Cmd+Shift+Z"))?)
        .separator()
        .item(&Native::cut(app, Some("剪切"))?)
        .item(&Native::copy(app, Some("拷贝"))?)
        .item(&Native::paste(app, Some("粘贴"))?)
        .item(&Native::select_all(app, Some("全选"))?)
        .build()?;
    let cutting = SubmenuBuilder::new(app, "剪切")
        .item(&action("ob.cut", "截取", Some("Cmd+1"))?)
        .item(&action("ob.split", "分割", Some("Cmd+2"))?)
        .build()?;
    let mode = SubmenuBuilder::new(app, "模式")
        .item(&action("ob.home", "首页", Some("Cmd+0"))?)
        .separator()
        .item(&cutting)
        .item(&action("ob.join", "拼接", Some("Cmd+3"))?)
        .item(&action("ob.transcode", "转码", Some("Cmd+4"))?)
        .build()?;
    let window = SubmenuBuilder::new(app, "窗口")
        .item(&Native::minimize(app, Some("最小化"))?)
        .item(&Native::fullscreen(app, Some("进入全屏"))?)
        .build()?;
    app.set_menu(MenuBuilder::new(app).items(&[&application, &file, &edit, &mode, &window]).build()?)?;
    Ok(())
}
#[cfg(not(target_os = "macos"))]
pub fn install(_: &tauri::App) -> tauri::Result<()> { Ok(()) }

/// Native popup menus stay above the mpv surface and provide system keyboard navigation.
#[tauri::command]
pub(crate) fn show_app_menu(window:tauri::Window,state:tauri::State<'_,crate::AppState>,has_media:bool,can_export:bool,has_output:bool,can_undo:bool,can_redo:bool,x:f64,y:f64) -> Result<(),String> {
    use tauri::{Manager,menu::{ContextMenu,MenuBuilder,MenuItem,SubmenuBuilder,CheckMenuItem}};
    let app=window.app_handle();
    let make=|| -> tauri::Result<_> {
        let item=|id:&str,title:&str,enabled:bool|MenuItem::with_id(app,id,title,enabled,None::<&str>);
        let playback=SubmenuBuilder::new(app,"播放")
            .item(&item("ob.play","播放 / 暂停",has_media)?)
            .item(&item("ob.stop","停止并返回当前视频开头",has_media)?)
            .separator()
            .item(&item("ob.forward5","快进 5 秒",has_media)?)
            .item(&item("ob.back5","后退 5 秒",has_media)?)
            .item(&item("ob.forward10","快进 10 秒",has_media)?)
            .item(&item("ob.back10","后退 10 秒",has_media)?)
            .separator()
            .item(&item("ob.frame.next","下一帧",has_media)?)
            .item(&item("ob.frame.previous","上一帧",has_media)?)
            .item(&item("ob.keyframe.next","下一关键帧",has_media)?)
            .item(&item("ob.keyframe.previous","上一关键帧",has_media)?)
            .build()?;
        let tracks=state.preview.lock().ok().and_then(|p|p.as_ref().map(crate::player_controls::tracks)).unwrap_or_default();
        let track_menu=|kind:&str,title:&str| -> tauri::Result<_> {
            let mut menu=SubmenuBuilder::new(app,title);let mut count=0;
            if has_media { for t in tracks.iter().filter(|t|t.kind==kind) {
                count+=1;
                let label=format!("轨道 #{}{}{}{}",t.id,
                    if t.language.is_empty(){String::new()}else{format!(" · {}",t.language)},
                    if t.title.is_empty(){String::new()}else{format!(" · {}",t.title.chars().take(60).collect::<String>())},
                    if t.codec.is_empty(){String::new()}else{format!(" · {}",t.codec)});
                menu=menu.item(&CheckMenuItem::with_id(app,format!("ob.track.{kind}.{}",t.id),label,true,t.selected,None::<&str>)?);
            }}
            if count==0 {menu=menu.item(&item(&format!("ob.empty.{kind}"),"无可选轨道",false)?);}
            menu=menu.separator().item(&item(&format!("ob.note.{kind}"),if kind=="audio" {"选择用于预览和导出"}else{"仅影响预览，导出使用源文件首个视频轨道"},false)?);
            if kind=="audio" {menu=menu.separator().item(&item("ob.mute","预览静音 / 恢复声音",has_media)?);}
            menu.build()
        };
        let edit=SubmenuBuilder::new(app,"编辑")
            .item(&item("ob.undo","撤销编辑",can_undo)?).item(&item("ob.redo","重做编辑",can_redo)?)
            .separator().item(&item("ob.picture","画面旋转与翻转…",has_media)?).build()?;
        let output=SubmenuBuilder::new(app,"输出设置")
            .item(&item("ob.export","本次导出…",can_export)?)
            .item(&item("ob.output.defaults","默认输出设置…",true)?)
            .build()?;
        MenuBuilder::new(app)
            .item(&item("ob.open","打开文件…",true)?)
            .item(&item("ob.close.current","关闭当前文件",has_media)?)
            .item(&item("ob.clear","关闭所有文件",has_media)?)
            .item(&item("ob.output.folder","打开输出文件夹",has_output)?)
            .separator()
            .item(&item("ob.project.new","新建工程",true)?)
            .item(&item("ob.project.open","打开工程文件…",true)?)
            .item(&item("ob.project.recent","最近工程与恢复副本…",true)?)
            .item(&item("ob.project.save","保存工程文件",true)?)
            .item(&item("ob.project.saveas","工程另存为…",true)?)
            .separator().item(&edit).item(&playback)
            .item(&item("ob.info","文件信息…",has_media)?)
            .item(&track_menu("video","视频轨道（预览）")?)
            .item(&track_menu("audio","音频轨道（预览和导出）")?)
            .separator().item(&output)
            .item(&item("ob.settings","设置…",true)?)
            .item(&item("ob.help","使用说明与快捷键…",true)?)
            .item(&item("ob.about","关于 OpenJoinCut…",true)?)
            .separator().item(&item("ob.exit","退出",true)?)
            .build()
    };
    let menu=make().map_err(|e|e.to_string())?;
    menu.popup_at(window,tauri::LogicalPosition::new(x,y)).map_err(|e|e.to_string())
}
