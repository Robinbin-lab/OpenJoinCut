use std::{collections::HashMap,path::{Path,PathBuf},process::Command};
use openjoincut_engine::{picture::Picture,command::EncodeOptions,hw::Hardware,plan::{Mode,Strategy},probe::probe,smart_merge,MergeOptions,
    timeline::{render_timeline,TimelineItem,TimelineOptions},split::{split_file,SplitBy,SplitOptions},capture::{capture_frame,CaptureOptions}};
struct Fixture(PathBuf);
impl Fixture {
    fn new(tag:&str)->Self{
        let dir=std::env::temp_dir().join(format!("ob-picture-{}-{tag}",std::process::id()));std::fs::create_dir_all(&dir).unwrap();
        let source=dir.join("source.mp4");
        let status=Command::new("ffmpeg").args(["-v","error","-y","-f","lavfi","-i",
            "color=red:s=160x96:r=8:d=1,drawbox=x=80:y=0:w=80:h=48:c=green:t=fill,drawbox=x=0:y=48:w=80:h=48:c=blue:t=fill,drawbox=x=80:y=48:w=80:h=48:c=yellow:t=fill",
            "-f","lavfi","-i","sine=f=440:r=48000:d=1","-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac"]).arg(&source).status().unwrap();assert!(status.success());Self(dir)
    }
    fn source(&self)->String{self.0.join("source.mp4").to_string_lossy().into_owned()}
}
impl Drop for Fixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
fn quadrants(path:&Path)->Vec<char>{
    // Sample centers at native resolution: scaling to 2x2 in YUV420 merges chroma.
    let info=probe("ffprobe",&path.to_string_lossy()).unwrap();
    let (w,h)=(info.video.width as usize,info.video.height as usize);
    let out=Command::new("ffmpeg").args(["-v","error","-i"]).arg(path).args(["-frames:v","1","-f","rawvideo","-pix_fmt","rgb24","-"]).output().unwrap();
    assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));assert_eq!(out.stdout.len(),w*h*3);
    [(w/4,h/4),(3*w/4,h/4),(w/4,3*h/4),(3*w/4,3*h/4)].iter().map(|&(x,y)|{
        let p=&out.stdout[(y*w+x)*3..][..3];
        if p[0]>180&&p[1]>180{'Y'}else if p[0]>180{'R'}else if p[2]>180{'B'}else{'G'}
    }).collect()
}
fn expected(p:&Picture)->Vec<char>{
    let mut a=vec!['R','G','B','Y'];for _ in 0..p.rotation/90 {a=vec![a[2],a[0],a[3],a[1]];}
    if p.flip_horizontal {a.swap(0,1);a.swap(2,3);}if p.flip_vertical{a.swap(0,2);a.swap(1,3);}a
}
fn verify(path:&Path,p:&Picture){
    let info=probe("ffprobe",&path.to_string_lossy()).unwrap();let size=if p.rotation%180==90{(96,160)}else{(160,96)};
    assert_eq!((info.video.width,info.video.height),size);assert_eq!(quadrants(path),expected(p));
    let output=Command::new("ffmpeg").args(["-v","error","-i"]).arg(path).args(["-f","null","-"]).output().unwrap();assert!(output.status.success());assert!(output.stderr.is_empty(),"{}",String::from_utf8_lossy(&output.stderr));
}
#[test]
fn all_rotations_and_mirrors_are_baked_into_actual_pixels(){
    let f=Fixture::new("orientations");
    for (i,(rotation,h,v)) in [(90,false,false),(180,false,false),(270,false,false),(0,true,false),(0,false,true),(90,true,false),(90,false,true),(270,true,true)].into_iter().enumerate(){
        let picture=Picture{rotation,flip_horizontal:h,flip_vertical:v};let out=f.0.join(format!("out-{i}.mp4"));
        let result=smart_merge("ffmpeg",&[f.source()],&out.to_string_lossy(),&MergeOptions{mode:Mode::Auto,hardware:Some(Hardware::cpu()),encode:EncodeOptions{picture:picture.clone(),..Default::default()},..Default::default()},|_|{}).unwrap();
        assert_eq!(result.strategy,Strategy::EncodeConcat);verify(&out,&picture);
    }
}
#[test]
fn timeline_split_and_capture_share_picture_adjustments(){
    let f=Fixture::new("routes");let picture=Picture{rotation:90,flip_horizontal:true,flip_vertical:false};let info=probe("ffprobe",&f.source()).unwrap();
    let encode=EncodeOptions{picture:picture.clone(),..Default::default()};let out=f.0.join("cut.mp4");
    render_timeline("ffmpeg",&[TimelineItem::new(f.source(),0.25,0.75)],&HashMap::from([(f.source(),info.clone())]),&out.to_string_lossy(),&TimelineOptions{encode:encode.clone(),..Default::default()},|_|{}).unwrap();verify(&out,&picture);
    let result=split_file("ffmpeg",&f.source(),&info,SplitBy::Count(2),"mp4",&SplitOptions{encode,..Default::default()},|_|{}).unwrap();
    for output in result.outputs{verify(Path::new(&output),&picture);}
    let image=f.0.join("frame.png");capture_frame("ffmpeg",&f.source(),&image.to_string_lossy(),&CaptureOptions{picture:picture.clone(),..Default::default()}).unwrap();assert_eq!(quadrants(&image),expected(&picture));
}
#[test]
fn forced_copy_rejects_picture_changes_without_touching_output(){
    let f=Fixture::new("reject");let out=f.0.join("keep.mp4");std::fs::write(&out,b"existing output").unwrap();
    let result=smart_merge("ffmpeg",&[f.source()],&out.to_string_lossy(),&MergeOptions{mode:Mode::Copy,hardware:Some(Hardware::cpu()),encode:EncodeOptions{picture:Picture{rotation:90,..Default::default()},..Default::default()},..Default::default()},|_|{});
    assert!(result.unwrap_err().to_string().contains("重新编码"));assert_eq!(std::fs::read(out).unwrap(),b"existing output");
}

#[test]
fn source_display_matrix_precedes_user_rotation() {
    let f=Fixture::new("metadata");let source=f.0.join("phone.mp4");
    assert!(Command::new("ffmpeg").args(["-v","error","-y","-display_rotation","-90","-i"]).arg(f.source()).args(["-c","copy"]).arg(&source).status().unwrap().success());
    let info=probe("ffprobe",&source.to_string_lossy()).unwrap();assert_eq!(info.video.rotate,90);assert_eq!(info.video.display_dimensions(),(96,160));
    for rotation in [0,90] {
        let picture=Picture{rotation,..Default::default()};let out=f.0.join(format!("phone-out-{rotation}.mp4"));
        smart_merge("ffmpeg",&[source.to_string_lossy().into_owned()],&out.to_string_lossy(),&MergeOptions{mode:Mode::Encode,hardware:Some(Hardware::cpu()),encode:EncodeOptions{picture,..Default::default()},..Default::default()},|_|{}).unwrap();
        verify(&out,&Picture{rotation:rotation+90,..Default::default()});
        assert_eq!(probe("ffprobe",&out.to_string_lossy()).unwrap().video.rotate,0,"export must bake the orientation only once");
    }
}

#[test]
fn duplicate_materials_keep_independent_picture_overrides() {
    use openjoincut_engine::probe::SourceOptions;
    let f=Fixture::new("per-material");let out=f.0.join("joined.mp4");
    let rotated=Picture{rotation:180,..Default::default()};
    smart_merge("ffmpeg",&[f.source(),f.source()],&out.to_string_lossy(),&MergeOptions{
        hardware:Some(Hardware::cpu()),sources:vec![SourceOptions{picture:Some(rotated.clone()),..Default::default()},SourceOptions::default()],..Default::default()
    },|_|{}).unwrap();
    for (time,expected_picture) in [(0.5,rotated),(1.5,Picture::default())] {
        let frame=f.0.join(format!("frame-{time}.png"));
        capture_frame("ffmpeg",&out.to_string_lossy(),&frame.to_string_lossy(),&CaptureOptions{time,..Default::default()}).unwrap();
        assert_eq!(quadrants(&frame),expected(&expected_picture));
    }
}
