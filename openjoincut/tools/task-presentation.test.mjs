import {test} from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import vm from "node:vm";
const scope=vm.createContext({});
vm.runInContext(fs.readFileSync(new URL("../app/src/js/task-presentation.js",import.meta.url),"utf8"),scope);
const view=j=>scope.batchJobView(j),queue=(jobs,busy=false)=>scope.batchQueueView(jobs,busy);
test("success and warnings remain distinct; skipped is never success",()=>{
 const jobs=[{status:"done"},{status:"done",warnings:[{code:"OUTPUT_LARGER_THAN_INPUT",message:"full warning"}]},{status:"skipped"}];
 const result=queue(jobs);assert.match(result.summary,/已完成 2 \/ 3/);assert.match(result.summary,/已跳过 1/);assert.equal(result.title,"已完成");
 assert.equal(view(jobs[1]).warning,"成片体积大于原素材");assert.equal(view(jobs[1]).warnings[0].message,"full warning");
});
test("saved, pending-save and uncertain output do not collapse into success",()=>{
 const result=queue([{status:"save_error"},{status:"source_damaged"},{status:"output_invalid"},{status:"review_required"}]);
 assert.match(result.summary,/已完成 0 \/ 4/);assert.match(result.summary,/待保存 1/);assert.match(result.summary,/异常 3/);
 assert.match(view({status:"save_error"}).message,/无需重新转码/);
 assert.doesNotMatch(view({status:"review_required"}).status,/原视频有损坏/);
});
test("stop communicates restart of unfinished file, not pause",()=>{
 assert.match(view({status:"cancelled"}).message,/重新处理当前文件/);
 assert.match(queue([{status:"done"},{status:"cancelled"}]).title,/已停止/);
});
test("unknown states and unknown causes are not reported healthy",()=>{
 assert.equal(view({status:"future"}).status,"状态未知");
 assert.doesNotMatch(view({status:"error",error:"movie_error_name.mp4"}).message,/损坏/);
 assert.match(scope.userFacingError("Permission denied"),/权限/);
 assert.match(scope.userFacingError("No space left on device"),/空间不足/);
});
test("all-skipped task and live count are honest",()=>{
 assert.match(queue([{status:"skipped"}]).title,/已跳过/);
 assert.match(queue([{status:"running"}],true).title,/正在批量/);
});

class Element {
 constructor(tag="div"){this.tagName=tag.toUpperCase();this.children=[];this.dataset={};this.style={};this.attributes={};this.handlers={};this.open=false;this._text="";this.classList={toggle:()=>{},add:()=>{},remove:()=>{}};}
 set textContent(value){this._text=String(value);this.children=[];}
 get textContent(){return this._text+this.children.map(c=>c.textContent).join("");}
 append(...nodes){for(const node of nodes){if(node.parent)node.remove();node.parent=this;this.children.push(node);}}
 replaceChildren(...nodes){for(const c of this.children)c.parent=null;this.children=[];this._text="";this.append(...nodes);}
 insertBefore(node,before){if(node.parent)node.remove();const at=before?this.children.indexOf(before):this.children.length;node.parent=this;this.children.splice(at,0,node);}
 remove(){if(this.parent){const c=this.parent.children;c.splice(c.indexOf(this),1);this.parent=null;}}
 setAttribute(k,v){this.attributes[k]=String(v);}
 addEventListener(k,fn){this.handlers[k]=fn;}
}
const elements=new Map();
const get=id=>{if(!elements.has(id))elements.set(id,new Element());return elements.get(id);};
get("batchMeter").firstElementChild=new Element();
Object.assign(scope,{$:get,document:{createElement:tag=>new Element(tag),querySelectorAll:()=>[]},busy:false,batchCancelling:false,batchSaving:false,batchJobs:[],batchStartedAt:0,batchOverall:0,batchSettings:{repair_bframes:true},fmtDur:n=>String(n),performance:{now:()=>1000},retryBatchSaves:index=>{scope.savedIndex=index;},invoke:async()=>{}});
const batchSource=fs.readFileSync(new URL("../app/src/js/batch.js",import.meta.url),"utf8");
vm.runInContext('const batchStatus=s=>batchJobView({status:s}).status;'+batchSource.slice(batchSource.indexOf("const batchRows=new Map();"),batchSource.indexOf("async function startBatch")),scope);
const job=(status,index=0)=>({index,status,input:`/synthetic/video-${index}.mp4`,output:`/synthetic/output-${index}.mp4`,warnings:[],progress:0,error:"",retained_output:""});
test("render keeps expanded diagnostics and row identities across polling",()=>{
 scope.batchJobs=[{...job("done"),warnings:[{code:"OUTPUT_LARGER_THAN_INPUT",message:"the original complete warning"}],diagnostics:{execution_result:"completed",save_result:"saved",basic_checks_passed:true}}];
 scope.paintBatchQueue();const row=get("batchQueue").children[0],details=row.children[5];details.open=true;details.handlers.toggle();
 assert.match(details.textContent,/the original complete warning/);assert.equal(row.children[3].textContent,"成片体积大于原素材");
 scope.paintBatchQueue();assert.equal(get("batchQueue").children[0],row);assert.equal(row.children[5],details);assert.equal(details.open,true);
 assert.equal(row.attributes.role,"listitem");
});
test("save-only button dispatches existing save retry; no re-encoding path",()=>{
 scope.batchJobs=[{...job("save_error"),retained_output:"/synthetic/retained.mp4"}];scope.paintBatchQueue();
 const row=get("batchQueue").children[0];assert.match(row.textContent,/保存失败/);
 const retry=row.children[4].children.find(b=>b.textContent==="重试保存");assert.ok(retry);retry.onclick();assert.equal(scope.savedIndex,0);
});
test("uncertain output offers retained file but never normal play action",()=>{
 scope.batchJobs=[{...job("review_required"),retained_output:"/synthetic/retained.mp4"}];scope.paintBatchQueue();
 const row=get("batchQueue").children[0];assert.match(row.textContent,/处理异常/);assert.ok(row.children[4].children.some(b=>b.textContent==="查看生成文件"));assert.ok(!row.children[4].children.some(b=>b.textContent==="播放"));
});
test("project property order never invalidates a queue; source ordering still matters",()=>{
 const a={inputs:[{path:"a",source:{audio_stream:null,picture:{rotation:0,flip_horizontal:false,flip_vertical:false}}},{path:"b"}],settings:{codec:"hevc",execution:{mode:"direct",work_dir:"",verification:"sha256"}}};
 const b={settings:{execution:{verification:"sha256",work_dir:"",mode:"direct"},codec:"hevc"},inputs:[{source:{picture:{flip_vertical:false,flip_horizontal:false,rotation:0},audio_stream:null},path:"a"},{path:"b"}]};
 assert.equal(scope.stableBatchKey(a),scope.stableBatchKey(b));b.inputs.reverse();assert.notEqual(scope.stableBatchKey(a),scope.stableBatchKey(b));
});
test("restoring a historical project preserves save-only retry jobs",()=>{
 const restored=vm.createContext({appPreferences:{},projectClone:v=>JSON.parse(JSON.stringify(v)),files:[{path:"/sample.mp4",source:{audio_stream:null,picture:{flip_vertical:false,flip_horizontal:false,rotation:0}}}],sourceOptions:f=>f.source,effectivePicture:f=>f.source.picture,paintBatchSettings:()=>{}});
 vm.runInContext(fs.readFileSync(new URL("../app/src/js/task-presentation.js",import.meta.url),"utf8"),restored);
 vm.runInContext(batchSource.slice(batchSource.indexOf("const batchDefaults="),batchSource.indexOf("function paintBatchWorkspace")),restored);
 const result=vm.runInContext(`(()=>{const settings=batchDefaults();const key=JSON.stringify({inputs:[{path:"/sample.mp4",source:{audio_stream:null,picture:{rotation:0,flip_horizontal:false,flip_vertical:false}}}],settings});restoreBatchDocument({settings,key,jobs:[{index:0,status:"save_error",retained_output:"/retained.mp4"}]});return batchJobs;})()`,restored);
 assert.equal(result.length,1);assert.equal(result[0].status,"save_error");assert.equal(result[0].retained_output,"/retained.mp4");
});
test("preview error keeps technical text out of global status and available in details",()=>{
 const preview=fs.readFileSync(new URL("../app/src/js/preview.js",import.meta.url),"utf8");scope.setStatus=text=>{scope.previewStatus=text;};
 vm.runInContext(preview.slice(preview.indexOf("function showPreviewIssue")),scope);
 scope.showPreviewIssue("mpv: failed to create Mac OpenGL preview view");
 assert.doesNotMatch(scope.previewStatus,/mpv|OpenGL/);assert.match(get("previewIssueDetails").textContent,/OpenGL/);assert.equal(typeof get("previewRetry").onclick,"function");
});
test("warning summaries are factual while complete diagnostics remain unchanged",()=>{
 const warning={code:"FRAME_COUNT_METADATA_MISMATCH",message:"metadata detail: not a full-decode verdict"};
 assert.equal(scope.warningText(warning),"文件记录的帧数与原素材不同");
 assert.equal(warning.message,"metadata detail: not a full-decode verdict");
 assert.equal(view({status:"done",warnings:[warning]}).status,"已完成");
 assert.doesNotMatch(scope.warningText(warning),/丢帧|损坏|认证/);
});
test("structured source-audio failure identifies the file, track, stage and unknown media position",()=>{
 const failure={kind:"input_check",input:"/synthetic/second.mp4",stream_kind:"audio",stream_index:1,stage:"audio_check",media_time_seconds:null,exit_code:183,detail:"channel element 0.0 duplicate"};
 const error="导出失败："+JSON.stringify(failure),text=scope.userFacingError(error);
 assert.match(text,/second.mp4/);assert.match(text,/音轨 #1/);assert.match(text,/修复前检查/);assert.match(text,/位置：未知/);assert.doesNotMatch(text,/画面|13秒|13 秒/);
 assert.equal(scope.parseInputFailure(error).exit_code,183);
 const row=view({status:"error",error:"generic error",diagnostics:{input_failure:failure}});assert.match(row.message,/second.mp4/);assert.doesNotMatch(row.message,/已完成/);
});
test("timing results distinguish unsupported, failed and unrepairable inputs",()=>{
 const text=scope.timingSummary([{status:"unsupported",anomaly:false},{status:"error"},{status:"unsupported",anomaly:true},{status:"repairable"}]);
 for(const label of ["1 个暂不支持检测","1 个检测失败","1 个暂时无法修复","1 个可无损修复"])assert.ok(text.includes(label));
 assert.equal(scope.timingSummary([{status:"no_issue"}]),"开头抽查未发现时间轴异常");
});
test("merge timing inspection runs and preserves automatic repair selection",async()=>{
 const ui=new Map(),get=id=>{if(!ui.has(id))ui.set(id,new Element());return ui.get(id);};get("repairPolicy").value="lossless";
 let inspected=0;const source=fs.readFileSync(new URL("../app/src/js/bframes.js",import.meta.url),"utf8");
 const context=vm.createContext({$:get,document:{createElement:tag=>new Element(tag)},files:[{path:"/synthetic/input.mp4"}],appMode:"join",sourceOptions:()=>({}),exportPlan:null,refreshPlan:()=>{},invoke:async()=>{inspected++;return [{path:"/synthetic/input.mp4",status:"repairable",reason:"flattened_pts"}];},timingSummary:scope.timingSummary});
 vm.runInContext(source,context);assert.equal(typeof context.paintBframes,"function");await context.refreshBframes();
 assert.equal(inspected,1);assert.equal(get("repairBframes").checked,true);assert.equal(get("repairBframes").disabled,false);
 assert.equal(get("bframeStatus").textContent,"1 个可无损修复");assert.match(get("bframeHint").textContent,/无损修复/);
});
test("export result uses concise text and keeps original error and diagnostics in details",()=>{
 const source=fs.readFileSync(new URL("../app/src/js/export.js",import.meta.url),"utf8");get("jobMeter").firstElementChild=new Element();
 Object.assign(scope,{clearInterval:()=>{},jobTimer:null,jobPhase:"settings",pendingAudioRetry:null,setIcon:()=>{},fmtSize:n=>String(n),jobTotalDur:2,jobStart:0,appMode:"join",localStorage:{getItem:()=>"[]",setItem:()=>{}}});
 vm.runInContext(source.slice(source.indexOf("function finishJobDialog"),source.indexOf('listen("merge-progress"')),scope);
 scope.finishJobDialog("done","original execution message",{elapsed_ms:1000,output_bytes:10,output:"/synthetic/out.mp4",diagnostics:{operation:{warnings:[{code:"OUTPUT_LARGER_THAN_INPUT",message:"full original diagnostic"}]}}});
 assert.equal(get("jobTitle").textContent,"已完成");assert.equal(get("jobMessage").textContent,"成片体积大于原素材");
 assert.match(get("jobTechnicalRaw").textContent,/original execution message/);assert.match(get("jobTechnicalRaw").textContent,/full original diagnostic/);
 scope.finishJobDialog("error","Permission denied");assert.match(get("jobMessage").textContent,/目录不可写/);assert.match(get("jobTechnicalRaw").textContent,/Permission denied/);
});

test("completed-output retry stays separate from input failure",()=>{
 const pending={kind:"output_pending",path:"/synthetic/result.mp4",message:"保存交接失败"};
 assert.equal(scope.parseOutputPending("导出失败："+JSON.stringify(pending)).path,pending.path);
 assert.match(scope.userFacingError(JSON.stringify(pending)),/无需重新编码/);
 assert.equal(scope.parseOutputPending(JSON.stringify({kind:"input_check",path:pending.path})),null);
 assert.match(scope.userFacingError("输出文件名过长，请重试"),/缩短/);
});

function workspaceTestContext(snapshot) {
 const context=vm.createContext({snapshot,projectWorking:false,mediaImporting:0,preferencesSaving:false,$:()=>new Element(),listen:()=>{}});
 vm.runInContext(fs.readFileSync(new URL("../app/src/js/project.js",import.meta.url),"utf8"),context);
 vm.runInContext(`
   projectSnapshot=()=>snapshot;
   projectBaseline=projectEditFingerprint();
   projectInitialized=true;
   projectRevision=1;
   projectPublishedSnapshot=workspaceSnapshot();
 `,context);
 return context;
}
test("queue progress and empty mode navigation do not hide real workspace edits",()=>{
 const snapshot={files:[],mode:"join",batch:{settings:{codec:"hevc"},jobs:[],key:""}};
 const ws=workspaceTestContext(snapshot);
 snapshot.mode="transcode";
 assert.equal(ws.isProjectDirty(),false);
 snapshot.files.push({path:"sample.mp4"});
 assert.equal(ws.isProjectDirty(),true);
 vm.runInContext("projectBaseline=projectEditFingerprint()",ws);
 snapshot.batch.jobs=[{status:"running",progress:50}];
 snapshot.batch.key="planned queue";
 assert.equal(ws.isProjectDirty(),false);
 snapshot.batch.jobs[0].status="done";
 assert.equal(ws.isProjectDirty(),false);
 snapshot.batch.settings.codec="h264";
 assert.equal(ws.isProjectDirty(),true);
});
test("explicit replacement is scoped to the published edit and cannot replace later edits",()=>{
 const snapshot={files:[],mode:"join",batch:{settings:{},jobs:[],key:""}};
 const ws=workspaceTestContext(snapshot);
 snapshot.files.push({path:"edited.mp4"});
 vm.runInContext("projectRevision=2; projectPublishedSnapshot=workspaceSnapshot()",ws);
 assert.equal(ws.mayAdoptAgentWorkspace({}),false);
 assert.equal(ws.mayAdoptAgentWorkspace({replace_revision:2}),true);
 snapshot.files.push({path:"newer-edit.mp4"});
 assert.equal(ws.mayAdoptAgentWorkspace({replace_revision:2}),false);
 ws.projectWorking=true;
 assert.equal(ws.mayAdoptAgentWorkspace({replace_revision:2}),false);
});

test("audio compatibility retry distinguishes structured compatibility from decode and save errors",()=>{
 const make=reason=>JSON.stringify({kind:"merge_audio_compatibility",reason,message:"original diagnostic"});
 assert.match(scope.userFacingError(make("audio_timing")),/时间轴无法直接拼接/);
 assert.match(scope.userFacingError(make("audio_encoding_required")),/无法原样保存音轨/);
 assert.equal(scope.parseMergeAudioCompatibility(make("video_timing")),null);
 assert.equal(scope.parseMergeAudioCompatibility("audio clock changed"),null);
 assert.equal(scope.parseMergeAudioCompatibility(JSON.stringify({kind:"input_check",stream_kind:"audio"})),null);
 assert.equal(scope.parseMergeAudioCompatibility(JSON.stringify({kind:"output_pending",path:"/result.mp4"})),null);
});
test("timestamp review stays visible and separate from success",()=>{
 const j={status:"review_required",diagnostics:{basic_checks_passed:true,process:{log:{video_timestamp_lines:2}}},warnings:[{code:"VIDEO_TIMESTAMP_ANOMALY"}]};
 assert.equal(view(j).warning,"视频时间戳异常");
 assert.match(view(j).message,/暂存/);
 assert.notEqual(view(j).status,"已完成");
});

test("paused batch keeps rows, freezes elapsed time, and resumes by ID",async()=>{
 const requests=[];
 Object.assign(scope,{busy:true,batchShowingProgress:true,agentTaskId:"active",invoke:async(name,payload)=>requests.push([name,payload.taskId,payload.paused])});
 scope.batchJobs=[0,1].map(i=>({...job("running",i),stage:"encoding",progress:36}));
 scope.syncBatchRun({state:"running",elapsed_ms:500,can_pause:true});
 scope.paintBatchQueue();
 await get("batchPause").onclick();
 scope.syncBatchRun({state:"pausing",elapsed_ms:530,can_pause:true});
 scope.paintBatchQueue();
 assert.equal(get("batchPause").disabled,true);
 scope.syncBatchRun({state:"paused",elapsed_ms:540,can_pause:true});
 scope.paintBatchQueue();
 assert.equal(get("batchPause").textContent,"继续");
 assert.equal(get("batchJobTitle").textContent,"已暂停");
 const stats=get("batchJobStats").textContent;
 scope.performance.now=()=>52000;
 scope.paintBatchQueue();
 assert.equal(get("batchJobStats").textContent,stats);
 for(const row of get("batchQueue").children)assert.equal(row.children[1].textContent,"已暂停 36%");
 await get("batchPause").onclick();
 assert.deepEqual(requests,[["pause_batch","active",true],["pause_batch","active",false]]);
});
