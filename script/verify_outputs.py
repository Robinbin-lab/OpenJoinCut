#!/usr/bin/env python3
"""Decode real application exports and verify duration, frames and audio alignment."""
import json
import subprocess
import sys
from pathlib import Path

root = Path(sys.argv[1])
expected = {
    "timing-short-aac.mp4": (4.023, 120),
    "smart-cut-ui.mp4": (6.4, 192),
    "project-restored-cut.mov": (1.6, 40),
    "timing-repaired.mp4": (4.032, 120),
    "timing-encoded.mp4": (4.032, 121),
    "timing-he-aac.mp4": (4.1, 120),
    "join-copy.mp4": (8, 240),
    "join-hybrid.mp4": (10, 300),
    "join-encode.mov": (10, 300),
    "join-speed.mp4": (5, 150),
    "cut-exact.mp4": (2, 60),
    "cut-copy.mp4": (3, 90),
    "split_part01.mkv": (2, 60),
    "split_part02.mkv": (2, 60),
}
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
