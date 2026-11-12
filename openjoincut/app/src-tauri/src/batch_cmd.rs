//! One job ownership guard spans the whole queue, including cancellation/preflight.
use tauri::{AppHandle,State};
use openjoincut_engine::batch::{self,Input,Job,Settings};
use crate::AppState;
#[tauri::command]
pub async fn plan_batch(inputs:Vec<Input>,settings:Settings,stamp:String)->Result<Vec<Job>,String>{
    let probe=openjoincut_engine::probe::ffprobe_from_ffmpeg(&crate::ffmpeg_bin());
    tauri::async_runtime::spawn_blocking(move||batch::plan(&probe,&inputs,&settings,&stamp)).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn start_batch(app:AppHandle,inputs:Vec<Input>,settings:Settings,jobs:Vec<Job>,all_jobs:Option<Vec<Job>>,task_id:Option<String>)->Result<Vec<Job>,String>{
    settings.validate()?;crate::agent::gui_run(app,inputs,settings,jobs,all_jobs,task_id).await
}

#[tauri::command]
pub async fn retry_batch_save(app:AppHandle,state:State<'_,AppState>,inputs:Vec<Input>,job:Job,settings:Option<Settings>,all_jobs:Option<Vec<Job>>)->Result<Job,String>{
    let (token,_guard)=state.begin_job()?;
    let settings=settings.unwrap_or_default();crate::agent::gui_save_session(&app,&inputs,&settings,all_jobs.unwrap_or_else(||vec![job.clone()]),&job);
    tauri::async_runtime::spawn_blocking(move||{let old=job.clone();match batch::retry_save_controlled(&crate::ffmpeg_bin(),job,&inputs,&token,|j|crate::agent::gui_saved(&app,&old,j.clone(),false)){
      Ok(result)=>{crate::agent::gui_saved(&app,&old,result.clone(),true);Ok(result)},Err(error)=>{let mut failed=old.clone();failed.error=error.clone();crate::agent::gui_saved(&app,&old,failed,true);Err(error)}
    }}).await.map_err(|e|e.to_string())?
}
