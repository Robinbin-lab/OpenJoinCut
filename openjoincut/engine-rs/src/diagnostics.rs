//! Bounded observations from the existing encode, not an additional decode pass.
use serde::{Deserialize, Serialize};

#[derive(Debug,Clone,Serialize,Deserialize,PartialEq)]
pub struct InputFailure {
    pub kind:String,
    pub input:String,
    pub stream_kind:String,
    pub stream_index:Option<u32>,
    pub stage:String,
    pub media_time_seconds:Option<f64>,
    pub exit_code:Option<i32>,
    pub detail:String,
    pub cleanup_warning:Option<String>,
}

const TAIL_BYTES: usize = 1024;
const EXAMPLE_BYTES: usize = 256;
const EXAMPLES: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressCounts {
    /// FFmpeg's output progress counter, not the number of decoded source frames.
    pub frame: Option<u64>,
    pub dup_frames: Option<u64>,
    pub drop_frames: Option<u64>,
    pub end_reported: bool,
}
impl ProgressCounts {
    pub(crate) fn observe(&mut self, line: &str) {
        let Some((key, value)) = line.trim().split_once('=') else { return };
        let number = value.trim().parse::<u64>().ok();
        match key {
            "frame" if number.is_some() => self.frame = number,
            "dup_frames" if number.is_some() => self.dup_frames = number,
            "drop_frames" if number.is_some() => self.drop_frames = number,
            "progress" if value == "end" => self.end_reported = true,
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogSummary {
    pub capture_complete: bool,
    /// Counts are matching log lines, not faulty packets or missing pictures.
    pub input_decode_error_lines: u64,
    pub error_lines: u64,
    pub warning_lines: u64,
    /// Encoder/muxer observations, never a count of proven duplicate pictures.
    #[serde(skip_serializing_if = "is_zero_count")]
    pub video_timestamp_lines: u64,
    /// Decoder reference-list observation, not proof of lost input data.
    #[serde(skip_serializing_if = "is_zero_count")]
    pub h264_reference_lines: u64,
    pub suspected_corruption_lines: u64,
    pub chapter_reference_error_lines: u64,
    pub issue_examples: Vec<String>,
    pub stderr_tail: String,
    pub tail_truncated: bool,
}
fn is_zero_count(n: &u64) -> bool { *n == 0 }

// The independent transcode maps video first. Older muxers name it 0:0.
// Match the emitting stream and message, not paths, ordinary warnings or audio.
fn video_timestamp_warning(line: &str, body: &str) -> bool {
    let video = line.starts_with("[vost#") || line.starts_with("[venc#");
    let corrected = (body.starts_with("non-monotonic dts") || body.starts_with("non-monotonous dts"))
        && body.contains("previous:") && body.contains("current:") && body.contains("changing to");
    (corrected && (video || body.contains("output stream 0:0;")))
        || (video && (body.starts_with("non-strictly-monotonic pts")
            || body.starts_with("non-monotonic pts")
            || (body.starts_with("invalid dts:") && body.contains("pts:"))))
}

impl LogSummary {
    pub(crate) fn observe(&mut self, line: &str) {
        let lower = line.to_ascii_lowercase();
        let severity=["[trace]","[debug]","[verbose]","[info]","[warning]","[error]","[fatal]","[panic]"].into_iter().filter_map(|v|lower.find(v).map(|p|(p,v))).min_by_key(|(p,_)|*p);
        let body=severity.map(|(p,v)|lower[p+v.len()..].trim()).unwrap_or(lower.as_str());
        let filename_summary=body.starts_with("input #")||body.starts_with("output #")||body.starts_with("opening '")||body.starts_with("reading option '")||body.starts_with("matched as ");
        let level_line=lower.starts_with('[');
        let input_error = !filename_summary && ( ["invalid nal unit size", "error splitting the input into nal units",
            "error while decoding", "error submitting packet to decoder", "error sending packet to decoder"]
            .iter().any(|pattern| lower.contains(pattern))
            || (lower.contains("[dec:") && lower.contains("invalid data found when processing input")));
        let chapter_error = !filename_summary && lower.contains("referenced qt chapter track not found");
        let mmco = !filename_summary && lower.starts_with("[h264 @ ")
            && body.starts_with("mmco: unref short failure");
        self.h264_reference_lines += u64::from(mmco);
        let error = mmco || input_error || chapter_error || (level_line && severity.is_some_and(|(_,level)|["[error]","[fatal]","[panic]"].contains(&level)));
        let suspected_corruption = !filename_summary && ["corrupt decoded frame", "packet corrupt", "missing reference picture", "concealing "].iter().any(|p|lower.contains(p));
        let warning = !filename_summary && ((level_line && severity.is_some_and(|(_,level)|level=="[warning]")) || ["corrupt decoded frame", "packet corrupt",
            "non-monotonous dts", "non-monotonic dts", "missing reference picture", "concealing "]
            .iter().any(|pattern| lower.contains(pattern)));
        if !filename_summary && video_timestamp_warning(&lower,body) {
            self.video_timestamp_lines += 1;
        }
        self.input_decode_error_lines += u64::from(input_error);
        self.error_lines += u64::from(error);
        self.warning_lines += u64::from(warning);
        self.suspected_corruption_lines += u64::from(suspected_corruption);
        self.chapter_reference_error_lines += u64::from(chapter_error);
        if (error || warning) && self.issue_examples.len() < EXAMPLES {
            let mut end = line.len().min(EXAMPLE_BYTES);
            while !line.is_char_boundary(end) { end -= 1; }
            let example = line[..end].to_string();
            if !self.issue_examples.contains(&example) { self.issue_examples.push(example); }
        }
        self.stderr_tail.push_str(line);
        self.stderr_tail.push('\n');
        if self.stderr_tail.len() > TAIL_BYTES {
            self.stderr_tail = crate::tail(&self.stderr_tail, TAIL_BYTES);
            self.tail_truncated = true;
        }
    }
    /// The existing ffprobe call uses -v error: nonempty stderr is an error
    /// observation even when the probe returns0. No additional probe is run.
    pub(crate) fn observe_probe_error(&mut self, line: &str) {
        let before = self.error_lines;
        self.observe(line);
        if !line.trim().is_empty() && self.error_lines == before { self.error_lines += 1; }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunDiagnostics {
    pub exit_code: Option<i32>,
    pub progress: ProgressCounts,
    pub log: LogSummary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warning {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranscodeDiagnostics {
    pub input_failure:Option<InputFailure>,
    pub observed_stage_error:bool,
    pub last_critical_stage:Option<StageRun>,
    pub process: RunDiagnostics,
    pub input_probe: LogSummary,
    pub repair_probe: Option<LogSummary>,
    /// Native packet-clock plan; bounded metadata, not a full decode verdict.
    pub timing_repair: Option<serde_json::Value>,
    pub failure_stage: Option<String>,
    pub failure_detail: Option<String>,
    pub output_probe: LogSummary,
    pub source_container_frames: Option<u64>,
    pub output_container_frames: Option<u64>,
    /// not_checked / not_applicable / unknown / metadata_matches / needs_review
    pub frame_count_comparison: String,
    pub basic_checks_passed: bool,
    pub execution_result:String,
    pub save_result:String,
    /// Metadata-only postconditions; never a claim of complete media integrity.
    pub basic_check: Option<crate::output_check::Check>,
    /// original / intermediate / unknown: process input provenance, not a guess at fault ownership.
    pub process_input_origin: String,
    pub stages:Vec<StageRun>,
    /// damaged_observed / not_observed (the latter does not certify the source).
    pub source_integrity: String,
}
impl TranscodeDiagnostics {
    pub(crate) fn started(process: RunDiagnostics, source_container_frames: Option<u64>) -> Self {
        Self { process, source_container_frames,execution_result:"completed".into(),save_result:"not_attempted".into(), frame_count_comparison: "not_checked".into(), ..Default::default() }
    }
    pub(crate) fn check_metadata(&mut self, output: Option<u64>, compare_counts: bool) {
        self.output_container_frames = output;
        self.frame_count_comparison = if !compare_counts { "not_applicable" }
            else { match (self.source_container_frames, output) {
                (Some(a), Some(b)) if a != b => "needs_review",
                (Some(_), Some(_)) => "metadata_matches",
                _ => "unknown",
            }}.into();
    }
    pub(crate) fn source_damaged(&self) -> bool {
        (self.process_input_origin!="intermediate" && self.process.log.input_decode_error_lines > 0) || self.input_probe.input_decode_error_lines > 0
    }
    pub(crate) fn needs_review(&self) -> bool {
        self.observed_stage_error || self.stages.iter().any(|s|stage_needs_review(&s.stage,&s.input_origin,&s.run)) || self.process.log.error_lines > 0 || self.process.log.suspected_corruption_lines > 0
            || self.process.log.video_timestamp_lines > 0
            || !self.process.log.capture_complete || !self.process.progress.end_reported
            || self.repair_probe.as_ref().is_some_and(|p| p.error_lines > 0)
            || self.input_probe.error_lines > self.input_probe.chapter_reference_error_lines
    }
    pub(crate) fn warnings(&self) -> Vec<Warning> {
        let mut warnings = Vec::new();
        let mut add = |code: &str, message: &str| warnings.push(Warning { code: code.into(), message: message.into() });
        let log = &self.process.log;
        for (probe, chapter_code, other_code, label) in [
            (Some(&self.input_probe), "INPUT_CHAPTER_REFERENCE_ERROR", "INPUT_PROBE_ERROR", "原素材"),
            (self.repair_probe.as_ref(), "REPAIR_CHAPTER_REFERENCE_ERROR", "REPAIR_PROBE_ERROR", "修复中间文件"),
            (Some(&self.output_probe), "OUTPUT_CHAPTER_REFERENCE_ERROR", "OUTPUT_PROBE_ERROR", "成片"),
        ] {
            let Some(probe) = probe else { continue };
            if probe.chapter_reference_error_lines > 0 {
                add(chapter_code, &format!("{label}探测报告 QT 章节引用目标不可用；不等同于章节全部丢失，也不据此判断丢帧或音画不同步。"));
            }
            if probe.error_lines > probe.chapter_reference_error_lines {
                add(other_code, &format!("{label}探测退出成功，但报告了错误，请查看本地诊断摘要。"));
            }
        }
        if self.process.exit_code == Some(0) && (!log.capture_complete || !self.process.progress.end_reported) {
            add("DIAGNOSTICS_INCOMPLETE", "处理已结束，但诊断日志或最终进度摘要不完整，不能据此判断没有异常。");
        }
        if log.input_decode_error_lines > 0 {
            add("INPUT_DECODE_ERROR", "输入解码或码流解析报告错误；容错转码可能跳过无法解码的内容，不代表编码器新增丢帧。");
        }
        if log.h264_reference_lines > 0 {
            let label = match self.process_input_origin.as_str() {
                "original" => "原视频", "intermediate" => "中间文件", _ => "输入视频",
            };
            add("H264_REFERENCE_ANOMALY", &format!("{label}解码时出现 H.264 参考帧异常，共 {} 条记录。请检查画面。", log.h264_reference_lines));
        }
        if log.error_lines > log.input_decode_error_lines + log.h264_reference_lines {
            add("FFMPEG_ERROR_LOG", "处理进程返回成功，但日志包含错误；请查看本地诊断摘要。");
        }
        if log.suspected_corruption_lines > 0 {
            add("SOURCE_CORRUPTION_SUSPECTED", "解码日志出现坏包、缺失参考帧或错误隐藏提示；输入完整性需复核（中间文件异常不能归咎原片），成片将隔离，不能按普通成功处理。");
        }
        if log.video_timestamp_lines > 0 {
            add("VIDEO_TIMESTAMP_ANOMALY", &format!("视频时间戳异常，共 {} 条记录。请检查播放是否流畅。", log.video_timestamp_lines));
        }
        if log.warning_lines > log.video_timestamp_lines {
            add("FFMPEG_WARNING_LOG", "处理日志包含警告；不等同于已经确认成片损坏。");
        }
        if self.frame_count_comparison == "needs_review" {
            add("FRAME_COUNT_METADATA_MISMATCH", "源与成片的容器帧数标记不同，需复核实际可解码画面；可能涉及源错误或非显示样本，尚未确认转码新增丢帧。");
        }
        for stage in &self.stages { if stage.run.log.error_lines>0||stage.run.log.warning_lines>0 {add("PROCESS_STAGE_DIAGNOSTIC",&format!("{} 阶段报告异常或警告；输入来源：{}（未据此将中间文件异常归咎原片）",stage.stage,stage.input_origin));} }
        if self.process.progress.drop_frames.is_some_and(|n| n > 0) {
            add("FFMPEG_REPORTED_DROPS", "FFmpeg 进度报告了丢帧计数；该计数不涵盖所有解码或编码异常。");
        }
        if self.process.progress.dup_frames.is_some_and(|n| n > 0) {
            add("FFMPEG_REPORTED_DUPLICATES", "FFmpeg 进度报告了重复帧计数；请结合任务帧率设置判断。");
        }
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovered_input_errors_remain_visible_on_success_with_zero_drop_counter() {
        let mut process = RunDiagnostics { exit_code: Some(0), ..Default::default() };
        process.log.capture_complete = true;
        process.log.observe("[h264 @ 0x1] [error] Invalid NAL unit size (100 > 4).");
        process.log.observe("[h264 @ 0x1] [error] Error splitting the input into NAL units.");
        process.progress.observe("frame=70314");
        process.progress.observe("drop_frames=0");
        process.progress.observe("progress=end");
        let mut d = TranscodeDiagnostics::started(process, Some(70328));
        d.check_metadata(Some(70314), true);
        let codes: Vec<_> = d.warnings().into_iter().map(|w|w.code).collect();
        assert!(codes.contains(&"INPUT_DECODE_ERROR".into()));
        assert!(codes.contains(&"FRAME_COUNT_METADATA_MISMATCH".into()));
        assert!(!codes.contains(&"FFMPEG_REPORTED_DROPS".into()));
        assert!(d.basic_check.is_none());
    }
    #[test]
    fn metadata_difference_is_not_checked_when_rate_or_speed_changes() {
        let mut d = TranscodeDiagnostics::started(Default::default(), Some(100));
        d.check_metadata(Some(200), false);
        assert_eq!(d.frame_count_comparison, "not_applicable");
        assert!(d.warnings().is_empty());
        d.check_metadata(None, true);
        assert_eq!(d.frame_count_comparison, "unknown");
        assert!(d.warnings().is_empty());
    }
    #[test]
    fn concealed_corruption_is_reviewed_while_generic_warning_does_not_claim_damage() {
        let mut run=RunDiagnostics {exit_code:Some(0),..Default::default()};run.log.capture_complete=true;run.progress.end_reported=true;
        run.log.observe("[warning] multiple codec tag options specified");
        let d=TranscodeDiagnostics::started(run.clone(),None);assert!(!d.needs_review()&&!d.source_damaged());
        run.log.observe("[h264 @ 0x1] [warning] concealing 30 DC, 30 AC, 30 MV errors in P frame");
        let d=TranscodeDiagnostics::started(run,None);assert!(d.needs_review());assert!(!d.source_damaged());assert!(d.warnings().iter().any(|w|w.code=="SOURCE_CORRUPTION_SUSPECTED"));
    }
    #[test]
    fn ordinary_summary_is_not_an_error_and_logs_are_utf8_bounded() {
        let mut log = LogSummary::default();
        log.observe("100 frames successfully decoded, 0 decoding errors");
        assert_eq!(log.error_lines, 0);
        for _ in 0..100 { log.observe(&format!("[warning] {}", "中文".repeat(1000))); }
        assert!(log.stderr_tail.len() <= TAIL_BYTES && log.tail_truncated);
        assert!(log.issue_examples.len() <= EXAMPLES);
        assert!(log.issue_examples.iter().all(|e| e.len() <= EXAMPLE_BYTES));
    }
    #[test]
    fn successful_output_probe_reports_chapter_reference_without_claiming_lost_chapters() {
        let mut d = TranscodeDiagnostics::default();
        d.output_probe.capture_complete = true;
        d.output_probe.observe_probe_error("[mov @ 0x1] Referenced QT chapter track not found");
        let warnings = d.warnings();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "OUTPUT_CHAPTER_REFERENCE_ERROR");
        assert_eq!(d.output_probe.chapter_reference_error_lines, 1);
        assert!(!warnings.iter().any(|w|w.code=="INPUT_DECODE_ERROR"));
        assert!(d.basic_check.is_none());
    }
}

// A small per-operation collector, scoped on the worker thread. No global task scheduler.
#[derive(Debug,Clone,Default,serde::Serialize,serde::Deserialize)]
pub struct OperationReport {
    pub runs: Vec<StageRun>,
    pub warnings: Vec<Warning>,
    pub basic_check: Option<crate::output_check::Check>,
    pub recovered_stages: Vec<StageRun>,
    #[serde(default)]
    pub observed_error: bool,
    #[serde(default)]
    pub last_critical_stage: Option<StageRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_chapter_recheck: Option<FinalChapterRecheck>,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FinalChapterRecheck {
    pub verified_chapters: usize,
    pub recovered_probes: usize,
}
#[derive(Debug,Clone,PartialEq,serde::Serialize,serde::Deserialize)]
pub struct StageRun {pub stage:String,pub input_origin:String,pub run:RunDiagnostics}
struct Active {
    sources: Vec<String>,
    report: OperationReport,
    chapter_probes: Vec<StageRun>,
    chapter_probe_count: usize,
    last_other_error: Option<StageRun>,
}
thread_local!{static ACTIVE:std::cell::RefCell<Vec<Active>>=const {std::cell::RefCell::new(Vec::new())};}
pub(crate) struct Scope;
impl Scope {
    pub fn new(sources: Vec<String>) -> Self {
        ACTIVE.with(|s| s.borrow_mut().push(Active {
            sources,
            report: Default::default(),
            chapter_probes: Vec::new(),
            chapter_probe_count: 0,
            last_other_error: None,
        }));
        Self
    }

    pub fn report(&self) -> OperationReport { current_report() }

    pub fn has_intermediate_chapter_errors(&self) -> bool {
        ACTIVE.with(|s| s.borrow().last().is_some_and(|a| a.chapter_probe_count > 0))
    }

    pub fn resolve_intermediate_chapters(&self, verified_chapters: usize) {
        ACTIVE.with(|s| {
            let mut scopes = s.borrow_mut();
            let Some(a) = scopes.last_mut() else { return };
            if a.chapter_probe_count == 0 { return; }
            a.report.runs.retain(|r| !intermediate_chapter_probe(&r.stage, &r.input_origin, &r.run));
            a.report.recovered_stages.append(&mut a.chapter_probes);
            a.report.final_chapter_recheck = Some(FinalChapterRecheck {
                verified_chapters,
                recovered_probes: std::mem::take(&mut a.chapter_probe_count),
            });
            a.report.observed_error = a.last_other_error.is_some();
            a.report.last_critical_stage = a.last_other_error.clone();
        });
    }
}
impl Drop for Scope{fn drop(&mut self){ACTIVE.with(|s|{s.borrow_mut().pop();});}}
pub(crate) fn notice(code:&str,message:String){ACTIVE.with(|s|{if let Some(a)=s.borrow_mut().last_mut(){if a.report.warnings.len()<32{a.report.warnings.push(Warning{code:code.into(),message});}}});}
pub(crate) fn recovered_chapter_stage(stage:&str,run:RunDiagnostics){ACTIVE.with(|s|{if let Some(a)=s.borrow_mut().last_mut(){a.report.recovered_stages.push(StageRun{stage:stage.into(),input_origin:"intermediate".into(),run});}});}
pub(crate) fn observe_run_inputs(stage:&str,inputs:&[String],run:&RunDiagnostics){ACTIVE.with(|s|{if let Some(a)=s.borrow_mut().last_mut(){
 let origin=if inputs.is_empty(){"unknown"}else if inputs.iter().all(|p|a.sources.contains(p)){"original"}else if inputs.iter().all(|p|!a.sources.contains(p)){"intermediate"}else{"mixed"};
 let mut d=TranscodeDiagnostics::started(run.clone(),None);d.process_input_origin=origin.into();
 for w in d.warnings(){if !a.report.warnings.iter().any(|x|x.code==w.code)&&a.report.warnings.len()<32{a.report.warnings.push(w);}}
 if stage_needs_review(stage,origin,run){
    let entry = StageRun {stage:stage.into(),input_origin:origin.into(),run:run.clone()};
    a.report.observed_error = true;
    a.report.last_critical_stage = Some(entry.clone());
    if intermediate_chapter_probe(stage, origin, run) {
        a.chapter_probe_count += 1;
        if a.chapter_probes.len() < 32 { a.chapter_probes.push(entry); }
    } else {
        a.last_other_error = Some(entry);
    }
 }
 // Keep exceptional stage summaries only; clean segments have no growing log payload.
 if (run.log.error_lines>0||run.log.warning_lines>0||!run.log.capture_complete)&&a.report.runs.len()<32{a.report.runs.push(StageRun{stage:stage.into(),input_origin:origin.into(),run:run.clone()});}
}});}
impl OperationReport {pub(crate) fn needs_review(&self)->bool{self.observed_error||self.runs.iter().any(|r|stage_needs_review(&r.stage,&r.input_origin,&r.run))}}

pub(crate) fn observe_probe(path:&str,log:LogSummary){if log.error_lines==0&&log.warning_lines==0{return;}let run=RunDiagnostics{exit_code:Some(0),progress:ProgressCounts{end_reported:true,..Default::default()},log};observe_run_inputs("metadata_probe",&[path.into()],&run);}
#[cfg(test)]mod closeout_tests{
 use super::*;
 #[test]fn filename_and_harmless_logs_do_not_become_damage(){let mut log=LogSummary::default();for line in ["[info] Input #0, mov, from '/synthetic/[error] packet corrupt.mp4':","Input #0, mov, from '/synthetic/error while decoding.mp4':","[info] 100 frames successfully decoded, 0 decoding errors","[info] packet summary"]{log.observe(line);}assert_eq!(log.error_lines+log.suspected_corruption_lines,0);log.observe("[mov @ 0x0] [warning] multiple codec tag options specified");assert_eq!(log.warning_lines,1);assert_eq!(log.input_decode_error_lines,0);}
 #[test]fn intermediate_diagnostic_is_not_proof_of_original_corruption(){let mut d=TranscodeDiagnostics::default();d.process.log.observe("[h264 @ 0x0] [error] Error while decoding");d.process_input_origin="intermediate".into();assert!(!d.source_damaged());assert!(d.needs_review());}
 #[test]fn exceptional_stage_provenance_and_warning_survive_scope(){let s=Scope::new(vec!["/synthetic/original.mp4".into()]);let mut run=RunDiagnostics::default();run.exit_code=Some(0);run.log.capture_complete=true;run.progress.end_reported=true;run.log.observe("[h264 @ 0] [warning] non-monotonous DTS");observe_run_inputs("joining",&["/synthetic/part.ts".into()],&run);assert_eq!(s.report().runs[0].input_origin,"intermediate");assert!(!s.report().warnings.is_empty());assert!(!s.report().needs_review());}
}

#[cfg(test)]mod chapter_origin_tests {use super::*;#[test]fn known_input_chapter_issue_is_warned_not_claimed_as_new_damage(){let mut d=TranscodeDiagnostics::started(RunDiagnostics{exit_code:Some(0),progress:ProgressCounts{end_reported:true,..Default::default()},log:LogSummary{capture_complete:true,..Default::default()}},None);d.input_probe.observe_probe_error("[mov @ fixture] Referenced QT chapter track not found");assert!(!d.source_damaged());assert!(!d.needs_review());assert!(d.warnings().iter().any(|w|w.code=="INPUT_CHAPTER_REFERENCE_ERROR"));}}
pub(crate) fn current_report()->OperationReport{ACTIVE.with(|s|s.borrow().last().map(|a|a.report.clone()).unwrap_or_default())}

fn stage_needs_review(stage:&str,origin:&str,run:&RunDiagnostics)->bool{let chapter_only=stage=="metadata_probe"&&origin=="original"&&run.log.error_lines==run.log.chapter_reference_error_lines;(!chapter_only&&run.log.error_lines>0)||run.log.suspected_corruption_lines>0||!run.log.capture_complete}

fn intermediate_chapter_probe(stage: &str, origin: &str, run: &RunDiagnostics) -> bool {
    let log = &run.log;
    stage == "metadata_probe"
        && origin == "intermediate"
        && run.exit_code == Some(0)
        && log.capture_complete
        && log.chapter_reference_error_lines > 0
        && log.error_lines == log.chapter_reference_error_lines
        && log.input_decode_error_lines == 0
        && log.suspected_corruption_lines == 0
}
#[cfg(test)]mod bounded_fact_regression {
 use super::*;
 #[test]fn important_facts_outlive_the_32_stage_display_limit(){
  let scope=Scope::new(vec!["source".into()]);
  for _ in 0..40 {let mut run=RunDiagnostics::default();run.log.capture_complete=true;run.log.observe("[audit @ 0] [warning] ordinary diagnostic");observe_run_inputs("segment",&["source".into()],&run);}
  assert_eq!(scope.report().runs.len(),32);assert!(!scope.report().needs_review());
  let mut run=RunDiagnostics::default();run.log.capture_complete=true;run.log.observe("[h264 @ 0] [error] Error while decoding stream");observe_run_inputs("late segment",&["source".into()],&run);
  assert_eq!(scope.report().runs.len(),32);assert!(scope.report().needs_review());assert!(scope.report().observed_error);assert_eq!(scope.report().last_critical_stage.as_ref().unwrap().stage,"late segment");
  let stored=serde_json::to_string(&scope.report()).unwrap();let restored:OperationReport=serde_json::from_str(&stored).unwrap();assert!(restored.needs_review());
 }

 #[test]
 fn final_chapter_recheck_resolves_only_the_intermediate_probe_even_after_the_log_cap() {
    let scope = Scope::new(vec!["source".into()]);
    let mut warning = LogSummary { capture_complete: true, ..Default::default() };
    warning.observe("[mux @ 0] [warning] ordinary diagnostic");
    for _ in 0..32 { observe_probe("source", warning.clone()); }

    let mut chapter = LogSummary { capture_complete: true, ..Default::default() };
    chapter.observe_probe_error("[mov @ 0] Referenced QT chapter track not found");
    {
        let _isolated_scope = Scope::new(vec!["source".into()]);
        observe_probe("intermediate", chapter.clone());
        assert!(current_report().needs_review());
        _isolated_scope.resolve_intermediate_chapters(2);
        let report = current_report();
        assert!(!report.needs_review());
        assert_eq!(report.recovered_stages[0].run.log, chapter);
        assert_eq!(report.final_chapter_recheck.unwrap().verified_chapters, 2);
        let persisted = serde_json::to_vec(&current_report()).unwrap();
        assert!(!serde_json::from_slice::<OperationReport>(&persisted).unwrap().needs_review());
    }

    let mut media_error = chapter.clone();
    media_error.observe_probe_error("[h264 @ 0] Error while decoding stream");
    observe_probe("intermediate-with-media-error", media_error);
    observe_probe("another-intermediate", chapter.clone());
    scope.resolve_intermediate_chapters(2);
    let report = scope.report();
    assert_eq!(report.recovered_stages[0].run.log, chapter);
    assert!(report.needs_review());
    assert_eq!(report.last_critical_stage.unwrap().run.log.input_decode_error_lines, 1);
 }
}

#[cfg(test)]
mod transcode_clock_tests {
    use super::*;
    const CORRECTION: &str = "[vost#0:0/libx265 @ 0x1] [warning] Non-monotonic DTS; previous: 1001, current: 1001; changing to 1002.";
    #[test]
    fn successful_exit_and_metadata_do_not_clear_a_video_clock_correction() {
        let mut run = RunDiagnostics::default();
        run.exit_code = Some(0);
        run.progress.end_reported = true;
        run.log.capture_complete = true;
        for _ in 0..4 { run.log.observe("[mux @ 0] [warning] unrelated message"); }
        for _ in 0..40 { run.log.observe(CORRECTION); }
        let mut d = TranscodeDiagnostics::started(run, Some(178));
        d.check_metadata(Some(178), true);
        d.basic_checks_passed = true;
        assert!(d.needs_review() && !d.source_damaged());
        assert_eq!(d.process.log.video_timestamp_lines, 40);
        assert!(d.warnings().iter().any(|w| w.code == "VIDEO_TIMESTAMP_ANOMALY"));
        let restored: TranscodeDiagnostics = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
        assert!(restored.needs_review());
    }
    #[test]
    fn only_video_diagnostics_count() {
        let mut log: LogSummary = serde_json::from_str("{}").unwrap();
        log.observe(&CORRECTION.replace("vost#0:0/libx265", "aost#0:1/copy"));
        log.observe("[info] Input #0, from 'Non-monotonic DTS; previous: 1, current: 1; changing to 2.mp4'");
        log.observe("[vost#0:0 @ 0] [warning] Non-monotonic DTS");
        assert_eq!(log.video_timestamp_lines, 0);
        log.observe("[mp4 @ 0] [warning] Non-monotonous DTS in output stream 0:0; previous: 1, current: 1; changing to 2.");
        log.observe("[vost#0:0/libx265 @ 0] [warning] Non-strictly-monotonic PTS");
        assert_eq!(log.video_timestamp_lines, 2);
    }
}

#[test]
fn h264_reference_issue_is_not_a_damage_verdict_or_success() {
    let mut run = RunDiagnostics::default();
    run.log.capture_complete = true;
    run.progress.end_reported = true;
    run.exit_code = Some(0);
    run.log.observe("[info] Input #0, from 'mmco: unref short failure.mp4'");
    assert_eq!(run.log.h264_reference_lines,0);
    run.log.observe("[h264 @ 0xabc] [error] mmco: unref short failure");
    let mut d=TranscodeDiagnostics::started(run,Some(120));
    d.process_input_origin="original".into();
    d.basic_checks_passed=true;
    d.check_metadata(Some(120),true);
    assert!(d.needs_review() && !d.source_damaged());
    assert!(d.warnings().iter().any(|w| w.code=="H264_REFERENCE_ANOMALY" && w.message.contains("原视频")));
    d.process_input_origin="intermediate".into();
    assert!(d.warnings().iter().any(|w| w.message.contains("中间文件")));
    d.process_input_origin="original".into();
    d.process.log.observe("[h264 @ 0xabc] [error] Invalid NAL unit size");
    assert!(d.source_damaged());
}
