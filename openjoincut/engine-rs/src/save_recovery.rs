//! Reuse an owned completed output. Metadata-only checks; no encoder is launched.
use crate::{MergeError,output,output_check,diagnostics,CancelToken};
use serde::{Serialize,Deserialize};
use std::path::Path;
#[derive(Clone,Serialize,Deserialize)]
pub(crate) struct Recovery {
 pub candidate:String,pub expected:output_check::Expected,pub inputs:Vec<String>,pub report:diagnostics::OperationReport,
 pub identity:output::Identity,pub bytes:u64,
}
pub(crate) fn retry(ffmpeg:&str,path:&str,cancel:&CancelToken)->Result<serde_json::Value,MergeError>{
 let started=std::time::Instant::now();let (mut stage,recovery)=output::StagedOutput::resume_save(path)?;
 if cancel.is_cancelled(){return Err(MergeError::Cancelled);}
 if recovery.report.needs_review(){return Err(MergeError::Io("处理记录包含重要异常，不能通过重试保存发布".into()));}
 let candidate=stage.recovery_candidate(&recovery)?;
 let (check,_,_)=output_check::inspect(&crate::probe::ffprobe_from_ffmpeg(ffmpeg),&candidate,&recovery.expected)?;
 output_check::require(&check,&candidate)?;
 if !crate::chapters::invalid_references(&candidate)?.is_empty(){return Err(MergeError::Io("章节引用仍异常，成片继续保留".into()));}
 if cancel.is_cancelled(){return Err(MergeError::Cancelled);}
 if Path::new(&candidate)!=Path::new(&stage.path()){stage.promote_registered(&recovery.candidate)?;}
 if cancel.is_cancelled(){return Err(MergeError::Cancelled);}
 let mut report=recovery.report;report.basic_check=Some(check);
 let destination=output::available_destination(stage.destination());
 output::protect_inputs(&destination,recovery.inputs.iter().map(String::as_str))?;
 stage.commit_new_to(&destination)?;stage.release();
 let cleanup=stage.cleanup_after_save();
 let bytes=std::fs::metadata(&destination).map_err(|e|MergeError::Io(e.to_string()))?.len();
 Ok(serde_json::json!({"output":destination,"output_bytes":bytes,"elapsed_ms":started.elapsed().as_millis() as u64,"cancelled":false,"diagnostics":{"operation":report,"output_cleanup":cleanup}}))
}
