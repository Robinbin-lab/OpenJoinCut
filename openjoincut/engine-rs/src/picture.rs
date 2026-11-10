//! Project-wide picture adjustments, shared by planning, export and preview.
use serde::{Deserialize, Serialize};
use crate::{plan::{self, Mode, Plan, TargetOverride}, probe::MediaInfo};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Picture {
    pub rotation: u16,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
}
impl Picture {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.rotation, 0|90|180|270) { return Err("旋转角度必须为 0、90、180 或 270 度".into()); }
        Ok(())
    }
    pub fn active(&self) -> bool { self.rotation != 0 || self.flip_horizontal || self.flip_vertical }
    pub fn filters(&self) -> Vec<String> {
        let mut f:Vec<String> = match self.rotation {
            90 => vec!["transpose=clock".into()], 180 => vec!["hflip".into(),"vflip".into()],
            270 => vec!["transpose=cclock".into()], _ => vec![],
        };
        if self.flip_horizontal { f.push("hflip".into()); }
        if self.flip_vertical { f.push("vflip".into()); }
        f
    }
    pub fn dimensions(&self, width:u32, height:u32) -> (u32,u32) {
        if self.rotation % 180 == 90 { (height,width) } else { (width,height) }
    }
}
pub fn export_plan(inputs:&[MediaInfo], mode:Mode, hw:&crate::hw::Hardware,
    ov:Option<&TargetOverride>, speed:Option<f64>, tone_map:bool, ext:&str, picture:&Picture) -> Result<Plan,String> {
    picture.validate()?;
    for input in inputs { if let Some(p)=&input.picture_override {p.validate()?;} }
    let active=inputs.iter().any(|i|i.picture_override.as_ref().unwrap_or(picture).active());
    if active && mode == Mode::Copy { return Err("高速模式不可用：旋转或翻转画面需要重新编码".into()); }
    let mut p=plan::export_plan(inputs,if active{Mode::Encode}else{mode},hw,ov,speed,tone_map,ext)?;
    if active && ov.is_none_or(|o|o.width.is_none() && o.height.is_none()) {
        let first=&inputs[0];let adjustment=first.picture_override.as_ref().unwrap_or(picture);
        let (w,h)=first.video.display_dimensions();
        (p.target.video.width,p.target.video.height)=adjustment.dimensions(w,h);
    }
    Ok(p)
}

/// An explicit repair policy may convert an unsupported audio codec while
/// retaining a provably compatible video stream. Keep strict-fast availability
/// separate: this is a smart compatibility route, not an all-stream lossless one.
pub fn compatibility_plan(inputs:&[MediaInfo],mode:Mode,hw:&crate::hw::Hardware,ov:Option<&TargetOverride>,speed:Option<f64>,
    tone_map:bool,ext:&str,picture:&Picture,repair:bool,policy:crate::RepairPolicy)->Result<Plan,String>{
    let normal=export_plan(inputs,mode,hw,ov,speed,tone_map,ext,picture);
    if !repair || policy==crate::RepairPolicy::Lossless || mode==Mode::Encode ||
        crate::plan::copy_stream_reason(inputs,ext).is_none(){return normal;}
    let mut video_only=inputs.to_vec();for input in &mut video_only{input.audio=None;input.audio_index=None;}
    if let Ok(mut p)=export_plan(&video_only,Mode::Copy,hw,ov,speed,tone_map,ext,picture){
        p.inputs=inputs.to_vec();p.actions=inputs.iter().map(|i|if i.audio.is_some(){crate::FileAction::Remux}else{crate::FileAction::Copy}).collect();
        p.target.audio=crate::plan::plan(inputs,Mode::Encode,hw).target.audio;
        return Ok(p);
    }
    normal
}
