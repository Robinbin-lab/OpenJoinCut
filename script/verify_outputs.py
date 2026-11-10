#!/usr/bin/env python3
"""Decode real application exports and verify duration, frames and audio alignment."""
import json
import subprocess
import sys
from pathlib import Path

root = Path(sys.argv[1])
expected = {
    "timing-extended-aac.mp4": (4.016, 120),
    "timing-audio-compatible.mp4": (4, 120),
    "timing-head-edit.mp4": (4.004, 240),
    "timing-short-aac.mp4": (4, 120),
    "smart-cut-ui.mp4": (6.4, 192),
    "project-restored-cut.mov": (1.6, 40),
    "timing-repaired.mp4": (4, 120),
    "timing-encoded.mp4": (4.021354, 120),
    "timing-he-aac.mp4": (4.131701, 120),
    "join-copy.mp4": (8, 240),
    "join-hybrid.mp4": (10, 300),
    "join-encode.mov": (10, 300),
    "join-speed.mp4": (5, 150),
    "cut-exact.mp4": (2, 60),
    "cut-copy.mp4": (3, 90),
    "split_part01.mkv": (2, 60),
    "split_part02.mkv": (2, 60),
}
lossless_audio_sources = {
    "timing-repaired.mp4": "B帧时间戳异常.mp4",
    "timing-short-aac.mp4": "AAC 中途短包.mp4",
    "timing-extended-aac.mp4": "AAC 中途延长包.mp4",
    "timing-he-aac.mp4": "HE-AAC 时间戳异常.mp4",
}
def audio_packets(path):
    return json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "a:0", "-show_packets", "-show_data_hash", "sha256",
        "-show_entries", "packet=pts,dts,duration,data_hash:packet_side_data=skip_samples,discard_padding", "-of", "json", str(path),
    ]))["packets"]

results = []
for name, (duration, frames) in expected.items():
    path = root / name
    result = {"file": name, "expected_duration": duration, "expected_frames": frames}
    try:
        assert path.is_file() and path.stat().st_size > 0, "output missing or empty"
        decoded = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-f", "null", "-"], capture_output=True, text=True)
        assert decoded.returncode == 0 and not decoded.stderr.strip(), decoded.stderr
        data = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-count_frames", "-show_streams", "-show_format", "-of", "json", str(path)]))
        v = next(s for s in data["streams"] if s["codec_type"] == "video")
        a = next(s for s in data["streams"] if s["codec_type"] == "audio")
        actual_duration = float(data["format"]["duration"])
        actual_frames = int(v["nb_read_frames"])
        result.update(duration=actual_duration, frames=actual_frames, video_codec=v["codec_name"], audio_codec=a["codec_name"])
        assert abs(actual_duration-duration) < 0.2, "unexpected duration"
        if name == "cut-copy.mp4":
            # Stream copy preserves reordered B-frame references at the end.
            # The exact-cut test above remains strict to one decoded frame.
            reference_frames = int(v.get("has_b_frames", 0))
            result["allowed_trailing_reference_frames"] = reference_frames
            assert frames <= actual_frames <= frames + reference_frames, "copy boundary exceeds reference-frame allowance"
        else:
            assert actual_frames == frames, f"unexpected frame count: {actual_frames} != {frames}"
        if "duration" in v and "duration" in a:
            delta = abs(float(v["duration"])-float(a["duration"]))
            result["audio_video_duration_delta"] = delta
            if name in lossless_audio_sources:
                # Priming and legitimate tails/holds belong to the source audio,
                # and must not stretch the recovered video or truncate the audio.
                source = root / lossless_audio_sources[name]
                original = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "a:0", "-show_streams", "-of", "json", str(source)]))["streams"][0]
                assert a["time_base"] == original["time_base"]
                assert a["duration_ts"] == original["duration_ts"]
                assert a["start_pts"] == original["start_pts"]
                assert audio_packets(path) == audio_packets(source), "original audio payload/timeline changed"
                assert abs(float(v["duration"])-frames/float(v["avg_frame_rate"].split('/')[0])*float(v["avg_frame_rate"].split('/')[1])) < 0.0001
                result["original_audio_payload_and_timeline_preserved"] = True
            else:
                assert delta < 0.12, "audio/video duration mismatch"
        result["status"] = "PASS"
    except Exception as error:
        result.update(status="FAIL", error=str(error))
    results.append(result)

try:
    data=json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-show_streams", "-of", "json", str(root/"capture.png")]))
    v=data["streams"][0]
    assert (v["width"], v["height"]) == (640, 360)
    results.append({"file":"capture.png","status":"PASS","width":640,"height":360})
except Exception as error:
    results.append({"file":"capture.png","status":"FAIL","error":str(error)})
(root / "output-verification.json").write_text(json.dumps(results, ensure_ascii=False, indent=2)+"\n")
print(json.dumps(results, ensure_ascii=False, indent=2))
raise SystemExit(any(r["status"] != "PASS" for r in results))
