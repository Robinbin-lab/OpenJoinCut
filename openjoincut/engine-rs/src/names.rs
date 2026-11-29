//! Filename component limits without creating probe files. Keep generated suffixes intact.
use std::path::Path;
fn units(s:&str)->usize {
    #[cfg(any(target_os="macos",target_os="windows"))] {s.encode_utf16().count()}
    #[cfg(not(any(target_os="macos",target_os="windows")))] {s.len()}
}
pub(crate) fn fit(stem:&str,suffix:&str)->String {
    if units(stem)+units(suffix)<=255{return format!("{stem}{suffix}");}
    let mut shortened=stem.to_owned();
    while !shortened.is_empty()&&units(&shortened)+units("…")+units(suffix)>255{shortened.pop();}
    format!("{shortened}…{suffix}")
}
pub(crate) fn validate(path:&Path)->Result<(),String>{
    let name=path.file_name().and_then(|s|s.to_str()).ok_or("输出文件名无效")?;
    if name.contains('\0')||units(name)>255{return Err("输出文件名过长或无效，请缩短文件名后重试；尚未开始处理".into());}
    Ok(())
}
#[cfg(test)]mod tests {
 use super::*;
 #[test]fn generated_suffixes_fit_without_changing_normal_names(){assert_eq!(fit("clip","_H265_20261115_1800.mp4"),"clip_H265_20261115_1800.mp4");let s=fit(&"a".repeat(250)," (2).mp4");assert!(units(&s)<=255&&s.ends_with(" (2).mp4"));}
 #[test]fn invalid_names_fail_read_only(){assert!(validate(Path::new(&format!("{}.mp4","a".repeat(260)))).is_err());}
 #[cfg(target_os="macos")]
 #[test]fn chinese_names_are_counted_as_unicode_not_utf8_bytes(){assert!(validate(Path::new(&format!("{}.mp4","测".repeat(100)))).is_ok());let s=fit(&"测".repeat(250),"_H265_20261115_1800.mp4");assert!(s.encode_utf16().count()<=255);}
}
