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
    if picture.active() && mode == Mode::Copy { return Err("高速模式不可用：旋转或翻转画面需要重新编码".into()); }
    let mut p=plan::export_plan(inputs,if picture.active(){Mode::Encode}else{mode},hw,ov,speed,tone_map,ext)?;
    if picture.rotation % 180 == 90 && ov.is_none_or(|o|o.width.is_none() && o.height.is_none()) {
        std::mem::swap(&mut p.target.video.width,&mut p.target.video.height);
    }
    Ok(p)
}
