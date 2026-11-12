//! Remember ordinary window geometry, independently of projects. Sizes are
//! logical; physical positions are anchored to the saved monitor's work area.
use serde::{Deserialize, Serialize};
use std::{fs, io::{Read, Write}, path::{Path, PathBuf}, sync::{mpsc,atomic::{AtomicBool,Ordering}}, time::Duration};
use tauri::Manager;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Screen { name:Option<String>, x:i32, y:i32, width:u32, height:u32, scale:f64 }
impl Screen {
    fn from(m:&tauri::Monitor)->Self {
        let area=m.work_area();Self{name:m.name().cloned(),x:area.position.x,y:area.position.y,width:area.size.width,height:area.size.height,scale:m.scale_factor()}
    }
    fn valid(&self)->bool{self.width>0&&self.height>0&&self.scale.is_finite()&&self.scale>0.&&self.scale<=16.&&self.name.as_ref().is_none_or(|s|s.len()<=512)}
    fn same_area(&self,other:&Self)->bool{self.x==other.x&&self.y==other.y&&self.width==other.width&&self.height==other.height}
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement { x:i32, y:i32, screen:Screen }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedSize {
    version:u32, width:f64, height:f64,
    #[serde(default)] placement:Option<Placement>,
}
impl SavedSize {
    fn valid(&self)->bool {
        matches!(self.version,1|2) && (self.version==2||self.placement.is_none()) &&
        [self.width,self.height].iter().all(|n|n.is_finite()&&*n>=1.&&*n<=65536.) &&
        self.placement.as_ref().is_none_or(|p|p.screen.valid())
    }
    fn fit(self, width:f64, height:f64)->Self {
        Self{version:2,width:self.width.clamp(900f64.min(width),width),height:self.height.clamp(600f64.min(height),height),..self}
    }
}
fn select_screen<'a>(saved:&SavedSize,screens:&'a [Screen],fallback:usize)->Option<&'a Screen>{
    if let Some(p)=&saved.placement{
        if let Some(name)=&p.screen.name{
            let mut matches=screens.iter().filter(|s|s.name.as_ref()==Some(name));
            if let Some(s)=matches.next(){if matches.next().is_none(){return Some(s);}}
        }
        if let Some(s)=screens.iter().find(|s|s.same_area(&p.screen)&&s.scale==p.screen.scale){return Some(s);}
        if let Some(s)=screens.iter().find(|s|s.same_area(&p.screen)){return Some(s);}
    }
    screens.get(fallback).or_else(||screens.first())
}
fn restore(saved:SavedSize,screen:&Screen,chrome:(f64,f64))->SavedSize{
    let max_width=(screen.width as f64/screen.scale-chrome.0).max(1.);
    let max_height=(screen.height as f64/screen.scale-chrome.1).max(1.);
    let old_position=saved.placement.clone();let mut size=saved.fit(max_width,max_height);
    let outer_width=(size.width+chrome.0)*screen.scale;let outer_height=(size.height+chrome.1)*screen.scale;
    let(desired_x,desired_y)=if let Some(p)=old_position{
        // Relative logical offsets survive monitor rearrangement and DPI changes.
        (screen.x as f64+(p.x as f64-p.screen.x as f64)/p.screen.scale*screen.scale,
         screen.y as f64+(p.y as f64-p.screen.y as f64)/p.screen.scale*screen.scale)
    }else{(screen.x as f64+(screen.width as f64-outer_width)/2.,screen.y as f64+(screen.height as f64-outer_height)/2.)};
    let max_x=(screen.x as f64+screen.width as f64-outer_width).floor().max(screen.x as f64);
    let max_y=(screen.y as f64+screen.height as f64-outer_height).floor().max(screen.y as f64);
    size.placement=Some(Placement{x:desired_x.clamp(screen.x as f64,max_x).round() as i32,y:desired_y.clamp(screen.y as f64,max_y).round() as i32,screen:screen.clone()});size
}
fn move_to(window:&tauri::Window,p:&Placement){
    // macOS converts PhysicalPosition through the window's *current* backing
    // scale. A logical desktop position also works before crossing to a monitor
    // with a different scale, avoiding the old monitor's conversion.
    #[cfg(target_os="macos")]
    let _=window.set_position(tauri::LogicalPosition::new(p.x as f64/p.screen.scale,p.y as f64/p.screen.scale));
    #[cfg(not(target_os="macos"))]
    let _=window.set_position(tauri::PhysicalPosition::new(p.x,p.y));
}
fn path()->PathBuf {
    #[cfg(feature="qa")]
    if let Some(root)=std::env::var_os("OPENJOINCUT_QA_DIR"){return PathBuf::from(root).join("window-size.json");}
    crate::presets::config_dir().join("window-size.json")
}
fn read(path:&Path)->Option<SavedSize> {
    let mut bytes=Vec::new();fs::File::open(path).ok()?.take(4097).read_to_end(&mut bytes).ok()?;
    if bytes.len()>4096{return None;}
    serde_json::from_slice::<SavedSize>(&bytes).ok().filter(|s|s.valid())
}
fn write(path:&Path,size:&SavedSize)->std::io::Result<()> {
    let parent=path.parent().ok_or_else(||std::io::Error::other("window settings have no parent"))?;
    fs::create_dir_all(parent)?;
    let tmp=parent.join(format!(".window-size-{}.tmp",std::process::id()));
    let result=(||{
        let mut f=fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec_pretty(&size)?)?;f.sync_all()?;drop(f);
        crate::project::replace(&tmp,path)
    })();
    if result.is_err(){let _=fs::remove_file(&tmp);}result
}
enum Message { Size(SavedSize), Flush(mpsc::Sender<()>) }
pub(crate) struct WindowSizeStore { sender:mpsc::Sender<Message>, restoring:AtomicBool }

// One worker coalesces drag events; disk I/O never runs once per resize event.
fn writer(rx:mpsc::Receiver<Message>,path:PathBuf,initial:Option<SavedSize>){
    let mut latest=initial;let mut dirty=false;
    loop {
        let message=if dirty{rx.recv_timeout(Duration::from_millis(300))}else{rx.recv().map_err(|_|mpsc::RecvTimeoutError::Disconnected)};
        let reply=match message {
            Ok(Message::Size(size))=>{if latest.as_ref()!=Some(&size){latest=Some(size);dirty=true;}continue;},
            Ok(Message::Flush(reply))=>Some(reply),
            Err(mpsc::RecvTimeoutError::Timeout)=>None,
            Err(mpsc::RecvTimeoutError::Disconnected)=>{
                if dirty{if let Some(size)=&latest{let _=write(&path,size);}}return;
            }
        };
        if dirty{if let Some(size)=&latest{
            match write(&path,size){Ok(())=>dirty=false,Err(e)=>{eprintln!("Could not save main window size: {e}");dirty=false;}}
        }}
        if let Some(reply)=reply{let _=reply.send(());}
    }
}

pub(crate) fn install(app:&tauri::App){
    let path=path();let(tx,rx)=mpsc::channel();
    app.manage(WindowSizeStore{sender:tx,restoring:AtomicBool::new(true)});
    let handle=app.handle().clone();
    std::thread::spawn(move||{
        let saved=read(&path);let initial=saved.clone();std::thread::spawn(move||writer(rx,path,initial));
        let app=handle.clone();let _=handle.run_on_main_thread(move||restore_window(&app,saved));
    });
}
fn restore_window(app:&tauri::AppHandle,saved:Option<SavedSize>){
    if let Some(window)=app.get_webview_window("main").map(|w|w.as_ref().window()){
        let mut screens:Vec<_>=window.available_monitors().unwrap_or_default().iter().map(Screen::from).filter(Screen::valid).collect();
        let primary=window.primary_monitor().ok().flatten().or_else(||window.current_monitor().ok().flatten()).map(|m|Screen::from(&m));
        if screens.is_empty(){if let Some(s)=primary.clone().filter(Screen::valid){screens.push(s);}}
        let fallback=primary.as_ref().and_then(|p|screens.iter().position(|s|s.same_area(p))).unwrap_or(0);
        let saved=saved.unwrap_or(SavedSize{version:2,width:1180.,height:760.,placement:None});
        if let Some(screen)=select_screen(&saved,&screens,fallback){
            let scale=window.scale_factor().unwrap_or(1.);
            let chrome=window.outer_size().ok().zip(window.inner_size().ok()).map(|(outer,inner)|(outer.width.saturating_sub(inner.width) as f64/scale,outer.height.saturating_sub(inner.height) as f64/scale)).unwrap_or((0.,0.));
            let size=restore(saved,screen,chrome);let p=size.placement.as_ref().unwrap();
            let max_width=(screen.width as f64/screen.scale-chrome.0).max(1.);let max_height=(screen.height as f64/screen.scale-chrome.1).max(1.);
            // A small replacement display may be below the usual UI minimum.
            let _=window.set_min_size(Some(tauri::LogicalSize::new(900f64.min(max_width),600f64.min(max_height))));
            // Move to the target monitor first so its DPI governs logical sizing.
            move_to(&window,p);
            let _=window.set_size(tauri::LogicalSize::new(size.width,size.height));
            move_to(&window,p);
        }else{
            let size=saved.fit(1180.,760.);let _=window.set_size(tauri::LogicalSize::new(size.width,size.height));let _=window.center();
        }
        app.state::<WindowSizeStore>().restoring.store(false,Ordering::SeqCst);
        // Also upgrades size-only records without requiring the user to move.
        capture(&window);
    }else{app.state::<WindowSizeStore>().restoring.store(false,Ordering::SeqCst);}
}
fn capture(window:&tauri::Window){
    let Some(store)=window.try_state::<WindowSizeStore>()else{return;};if store.restoring.load(Ordering::SeqCst){return;}
    if window.label()!="main"||window.is_fullscreen().unwrap_or(true)||window.is_maximized().unwrap_or(true)||window.is_minimized().unwrap_or(true){return;}
    let Ok(physical)=window.inner_size()else{return;};let Ok(scale)=window.scale_factor()else{return;};
    let screen=window.current_monitor().ok().flatten().or_else(||window.primary_monitor().ok().flatten()).map(|m|Screen::from(&m)).filter(Screen::valid);
    let placement=window.outer_position().ok().zip(screen).map(|(p,screen)|Placement{x:p.x,y:p.y,screen});
    let logical=physical.to_logical::<f64>(scale);let size=SavedSize{version:2,width:logical.width,height:logical.height,placement};
    if size.valid(){let _=store.sender.send(Message::Size(size));}
}
pub(crate) fn event(window:&tauri::Window,event:&tauri::WindowEvent){
    if matches!(event,tauri::WindowEvent::Resized(_)|tauri::WindowEvent::Moved(_)|tauri::WindowEvent::ScaleFactorChanged{..}){capture(window);}
    if matches!(event,tauri::WindowEvent::CloseRequested{..}){capture(window);flush(window.app_handle());}
}
pub(crate) fn flush(app:&tauri::AppHandle){
    if let Some(window)=app.get_webview_window("main").map(|w|w.as_ref().window()){capture(&window);}
    if let Some(store)=app.try_state::<WindowSizeStore>(){
        let(tx,rx)=mpsc::channel();if store.sender.send(Message::Flush(tx)).is_ok(){let _=rx.recv_timeout(Duration::from_secs(2));}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logical_size_survives_a_smaller_screen_without_overflow(){
        let saved=SavedSize{version:2,width:2400.,height:1600.,placement:None};
        assert_eq!(saved.clone().fit(1440.,850.),SavedSize{version:2,width:1440.,height:850.,placement:None});
        assert_eq!(saved.fit(800.,500.),SavedSize{version:2,width:800.,height:500.,placement:None});
    }
    #[test]
    fn corrupted_state_is_ignored_and_exit_flush_keeps_the_latest_resize(){
        let dir=std::env::temp_dir().join(format!("ojc-window-state-{}",std::process::id()));fs::create_dir_all(&dir).unwrap();let path=dir.join("window-size.json");
        for bad in ["broken",r#"{"version":3,"width":1000,"height":700}"#,r#"{"version":1,"width":0,"height":700}"#]{fs::write(&path,bad).unwrap();assert!(read(&path).is_none());}
        let(tx,rx)=mpsc::channel();let target=path.clone();let worker=std::thread::spawn(move||writer(rx,target,None));
        let first=SavedSize{version:2,width:1040.,height:680.,placement:None};let last=SavedSize{version:2,width:1280.,height:820.,placement:Some(Placement{x:400,y:200,screen:left_screen()})};
        tx.send(Message::Size(first)).unwrap();tx.send(Message::Size(last.clone())).unwrap();let(ack,done)=mpsc::channel();tx.send(Message::Flush(ack)).unwrap();done.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(read(&path),Some(last));drop(tx);worker.join().unwrap();assert!(!dir.join(format!(".window-size-{}.tmp",std::process::id())).exists());fs::remove_dir_all(dir).unwrap();
    }
    fn left_screen()->Screen{Screen{name:Some("Left".into()),x:-3840,y:0,width:3840,height:2160,scale:2.}}
    fn positioned()->SavedSize{SavedSize{version:2,width:1040.,height:680.,placement:Some(Placement{x:-3440,y:200,screen:left_screen()})}}
    #[test]
    fn negative_monitor_coordinates_restore_exactly(){
        let original=positioned();let screens=vec![left_screen()];let chosen=select_screen(&original,&screens,0).unwrap();assert_eq!(restore(original.clone(),chosen,(0.,0.)),original);
    }
    #[test]
    fn monitor_rearrangement_and_dpi_keep_relative_logical_placement(){
        let old=positioned();let primary=Screen{name:Some("Main".into()),x:0,y:50,width:2560,height:1390,scale:2.};
        let moved=Screen{name:Some("Left".into()),x:-2880,y:100,width:2880,height:1620,scale:1.5};let screens=vec![primary,moved.clone()];
        let restored=restore(old.clone(),select_screen(&old,&screens,0).unwrap(),(0.,0.));let p=restored.placement.unwrap();assert_eq!((p.x,p.y),(-2580,250));assert_eq!((restored.width,restored.height),(1040.,680.));
    }
    #[test]
    fn unplugged_monitor_and_oversized_window_stay_inside_primary_work_area(){
        let mut old=positioned();old.width=2400.;old.height=1600.;let main=Screen{name:Some("Main".into()),x:0,y:50,width:2560,height:1390,scale:2.};let screens=vec![main.clone()];
        let restored=restore(old.clone(),select_screen(&old,&screens,0).unwrap(),(0.,0.));let p=restored.placement.unwrap();assert_eq!((p.x,p.y),(0,50));assert_eq!((restored.width,restored.height),(1280.,695.));
    }
    #[test]
    fn legacy_size_only_record_migrates_without_losing_dimensions(){
        let old:SavedSize=serde_json::from_str(r#"{"version":1,"width":1040,"height":680}"#).unwrap();assert!(old.valid());let restored=restore(old,&left_screen(),(0.,0.));assert_eq!((restored.version,restored.width,restored.height),(2,1040.,680.));assert!(restored.placement.is_some());
    }
    #[test]
    fn swapped_identical_monitors_follow_the_named_display(){
        let old=positioned();let other=Screen{name:Some("Other".into()),..left_screen()};let moved=Screen{x:0,..left_screen()};let screens=vec![other,moved.clone()];
        assert_eq!(select_screen(&old,&screens,0),Some(&moved));let p=restore(old,&moved,(0.,0.)).placement.unwrap();assert_eq!((p.x,p.y),(400,200));
    }
}
