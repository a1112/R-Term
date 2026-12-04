"""Analyze decoded sequence frames against measured display-refresh slots."""

import bisect
import math


def analyze_sequence_slots(events, source, capture_info, trial_start=None, trial_stop=None):
    result = {
        "status": "inconclusive",
        "passed": False,
        "measured_period_ms": None,
        "measured_refresh_hz": None,
        "clock_residual_p95_ms": None,
        "span_slots": 0,
        "complete_slots": 0,
        "idle_slots": 0,
        "unobserved_slots": 0,
        "unobserved_leading_slots": None,
        "unobserved_trailing_slots": None,
        "phase_discontinuities": 0,
        "duplicate_callback_slots": 0,
        "off_grid_samples": 0,
        "invalid_timestamps": 0,
        "invalid_or_unmatched_codes": 0,
        "size_mismatched_samples": 0,
        "source_missing_numbers": None,
        "source_frames_started_in_trial": None,
        "source_missing_numbers_in_trial": None,
        "source_frame_rate_hz": None,
        "adjacent_slot_repeats": 0,
        "adjacent_slot_reordered": 0,
        "adjacent_slot_source_gaps": 0,
        "adjacent_slot_emitted_unobserved": 0,
        "emitted_during_capture_gaps": 0,
        "complete_120_slot_windows": 0,
        "verified_120_slot_windows": 0,
        "reason": None,
    }
    displays = capture_info.get("displays", []) if capture_info else []
    modes = [item.get("mode_refresh_hz") for item in displays]
    result["reported_display_modes_hz"] = modes
    if not modes or any(not isinstance(hz, (int, float)) or not 119.0 <= hz <= 121.0 for hz in modes):
        result["reason"] = "120_hz_display_mode_not_reported"
        return result
    configured_pixels = capture_info.get("configured_pixels")
    scale = capture_info.get("point_pixel_scale")
    cap = capture_info.get("capture_cap_hz")
    if (not isinstance(cap, (int, float)) or not math.isfinite(cap) or cap < 120
            or not capture_info.get("point_pixel_scale_valid")
            or not isinstance(scale, (int, float)) or not math.isfinite(scale) or scale <= 0
            or capture_info.get("output_scale") != scale
            or not isinstance(configured_pixels, (list, tuple))
            or len(configured_pixels) != 2
            or any(not isinstance(value, int) or value <= 0 for value in configured_pixels)):
        result["reason"] = "native_120_hz_capture_not_configured"
        return result

    samples = []
    for event in events:
        timestamp = event["time"]
        if event["status"] not in ("complete", "idle") or event["clock"] != "display" or not math.isfinite(timestamp):
            result["invalid_timestamps"] += 1
            continue
        if samples and timestamp <= samples[-1]["time"]:
            result["invalid_timestamps"] += 1
            continue
        samples.append(event)
    if len(samples) < 120:
        result["reason"] = "insufficient_samples"
        return result

    # If an interval is halfway between whole slots, the number of missed
    # callbacks is ambiguous. Start a new segment instead of inventing slots.
    nominal_period = 1 / 120
    segments = [[(0, samples[0])]]
    for previous, sample in zip(samples, samples[1:]):
        gap = sample["time"] - previous["time"]
        step = round(gap / nominal_period)
        if gap < nominal_period / 4:
            result["duplicate_callback_slots"] += 1
            continue
        if step < 1 or abs(gap - step * nominal_period) >= nominal_period / 4:
            result["phase_discontinuities"] += 1
            segments.append([(0, sample)])
        else:
            segments[-1].append((segments[-1][-1][0] + step, sample))

    # Fit one period while allowing each segment its own phase. This avoids
    # integer-second boundaries and does not smooth over timing discontinuities.
    numerator = divisor = 0.0
    for segment in segments:
        mean_slot = sum(slot for slot, _ in segment) / len(segment)
        anchor = segment[0][1]["time"]
        mean_time = sum(sample["time"] - anchor for _, sample in segment) / len(segment)
        numerator += sum((slot - mean_slot) * (sample["time"] - anchor - mean_time)
                         for slot, sample in segment)
        divisor += sum((slot - mean_slot) ** 2 for slot, _ in segment)
    if divisor == 0:
        result["reason"] = "insufficient_clock_span"
        return result
    period = numerator / divisor
    if not math.isfinite(period) or not 0.98 * nominal_period <= period <= 1.02 * nominal_period:
        result["reason"] = "display_period_unreliable"
        return result
    result["measured_period_ms"] = period * 1000
    result["measured_refresh_hz"] = 1 / period

    # Extrapolate only at the sample's two edges. Without the trial bounds a
    # single good second within a much longer stalled capture could pass.
    if (trial_start is not None and trial_stop is not None
            and math.isfinite(trial_start) and math.isfinite(trial_stop)
            and trial_start <= samples[0]["time"] <= samples[-1]["time"] < trial_stop):
        result["unobserved_leading_slots"] = max(
            0, math.floor((samples[0]["time"] - trial_start) / period + 1e-7))
        result["unobserved_trailing_slots"] = max(
            0, math.ceil((trial_stop - samples[-1]["time"]) / period - 1e-7) - 1)

    result["size_mismatched_samples"] = sum(
        sample["status"] == "complete"
        and [sample.get("width"), sample.get("height")] != list(configured_pixels)
        for sample in samples)

    slot_segments = []
    residuals = []
    for segment in segments:
        mean_slot = sum(slot for slot, _ in segment) / len(segment)
        anchor = segment[0][1]["time"]
        mean_time = sum(sample["time"] - anchor for _, sample in segment) / len(segment)
        origin = anchor + mean_time - mean_slot * period
        slots = {}
        for slot, sample in segment:
            residual = abs(sample["time"] - (origin + slot * period))
            residuals.append(residual * 1000)
            if residual >= period / 4:
                result["off_grid_samples"] += 1
                continue
            slots[slot] = sample
        if slots:
            slot_segments.append(slots)
    result["clock_residual_p95_ms"] = sorted(residuals)[math.ceil(len(residuals) * 0.95) - 1]
    if not slot_segments:
        result["reason"] = "no_unambiguous_slots"
        return result

    for slots in slot_segments:
        span = max(slots) - min(slots) + 1
        result["span_slots"] += span
        result["complete_slots"] += sum(sample["status"] == "complete" for sample in slots.values())
        result["idle_slots"] += sum(sample["status"] == "idle" for sample in slots.values())
        result["unobserved_slots"] += span - len(slots)

    numbers = [item["number"] for item in source]
    if any(a >= b for a, b in zip(numbers, numbers[1:])) or any(
            item["id"] != item["number"] % 1024 for item in source):
        result["reason"] = "invalid_source_log"
        return result
    if trial_start is not None and trial_stop is not None and all("started" in item for item in source):
        source_in_trial = [item for item in source if trial_start <= item["started"] < trial_stop]
        result["source_frames_started_in_trial"] = len(source_in_trial)
        if source_in_trial:
            result["source_missing_numbers_in_trial"] = (
                source_in_trial[-1]["number"] - source_in_trial[0]["number"] + 1 - len(source_in_trial))
        if len(source_in_trial) > 1:
            duration = source_in_trial[-1]["started"] - source_in_trial[0]["started"]
            if duration > 0:
                result["source_frame_rate_hz"] = (len(source_in_trial) - 1) / duration

    matched = [(segment_id, slot, sample.get("source_number"))
               for segment_id, slots in enumerate(slot_segments)
               for slot, sample in sorted(slots.items()) if sample["status"] == "complete"]
    result["invalid_or_unmatched_codes"] = sum(number is None for _, _, number in matched)
    present_numbers = [number for _, _, number in matched if number is not None]
    if present_numbers:
        low, high = min(present_numbers), max(present_numbers)
        present = bisect.bisect_right(numbers, high) - bisect.bisect_left(numbers, low)
        result["source_missing_numbers"] = high - low + 1 - present

    for slots in slot_segments:
        complete_run = 0
        verified_run = 0
        previous_number = None
        for slot in range(min(slots), max(slots) + 1):
            sample = slots.get(slot)
            number = sample.get("source_number") if sample and sample["status"] == "complete" else None
            if number is None:
                complete_run = 0
                verified_run = 0
                previous_number = None
                continue
            complete_run += 1
            if complete_run >= 120:
                result["complete_120_slot_windows"] += 1
            verified_run = verified_run + 1 if previous_number is not None and number == previous_number + 1 else 1
            if verified_run >= 120:
                result["verified_120_slot_windows"] += 1
            if previous_number is not None:
                step = number - previous_number
                if step == 0:
                    result["adjacent_slot_repeats"] += 1
                elif step < 0:
                    result["adjacent_slot_reordered"] += 1
                elif step > 1:
                    emitted = bisect.bisect_left(numbers, number) - bisect.bisect_right(numbers, previous_number)
                    result["adjacent_slot_emitted_unobserved"] += emitted
                    result["adjacent_slot_source_gaps"] += step - 1 - emitted
            previous_number = number

    # A source number absent between nonadjacent captures is not proof that it
    # was never displayed. Report those numbers as unobserved, separately.
    for (a_segment, a_slot, a), (b_segment, b_slot, b) in zip(matched, matched[1:]):
        has_gap = a_segment != b_segment or b_slot - a_slot > 1
        if a is not None and b is not None and has_gap and b > a + 1:
            result["emitted_during_capture_gaps"] += (
                bisect.bisect_left(numbers, b) - bisect.bisect_right(numbers, a)
            )

    failure = (result["adjacent_slot_repeats"] or result["adjacent_slot_reordered"]
               or result["adjacent_slot_emitted_unobserved"] or result["idle_slots"])
    source_missing = (result["source_missing_numbers"] or 0) + (result["source_missing_numbers_in_trial"] or 0)
    uncertain = (result["invalid_timestamps"] or result["off_grid_samples"]
                 or result["duplicate_callback_slots"] or result["unobserved_slots"]
                 or result["phase_discontinuities"] or result["invalid_or_unmatched_codes"]
                 or result["size_mismatched_samples"]
                 or result["unobserved_leading_slots"] is None
                 or result["unobserved_trailing_slots"] is None
                 or result["unobserved_leading_slots"]
                 or result["unobserved_trailing_slots"]
                 or result["verified_120_slot_windows"] == 0)
    if failure:
        result.update(status="failed", reason="visible_slot_did_not_advance")
    elif source_missing:
        result.update(status="source_insufficient", reason="source_numbers_missing")
    elif uncertain:
        result.update(status="inconclusive", reason="capture_did_not_cover_all_slots")
    else:
        result.update(status="passed", passed=True)
    return result


def main():
    """Replay a saved run in a temporary directory; never modify its receipts."""
    import argparse
    import contextlib
    import io
    import json
    from pathlib import Path
    import shutil
    import tempfile

    # Import here to avoid a cycle when run.py imports this module.
    from run import summarize

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("result_dir", type=Path, help="directory containing a saved sequence report")
    args = parser.parse_args()
    original = args.result_dir
    metadata = json.loads((original / "report.json").read_text())
    if metadata.get("suite") != "sequence":
        parser.error("the saved report must use the sequence workload")

    with tempfile.TemporaryDirectory(prefix="rterm-sequence-slots-") as temp:
        replay = Path(temp)
        for filename in ("trials.jsonl", "frames.csv", "capture-info.json", "window.json"):
            shutil.copy2(original / filename, replay / filename)
        if (original / "foreground.json").is_file():
            shutil.copy2(original / "foreground.json", replay / "foreground.json")
        rows = [json.loads(line) for line in (replay / "trials.jsonl").read_text().splitlines()]
        for row in rows:
            filename = row["source_timing_file"]
            if Path(filename).name != filename:
                parser.error("source timing filenames must be local to the saved run")
            shutil.copy2(original / filename, replay / filename)
        with contextlib.redirect_stdout(io.StringIO()):
            summarize(replay, metadata)
        report = json.loads((replay / "report.json").read_text())

    result = {
        "original_strict_120fps_passed": metadata.get("strict_120fps_passed"),
        "replayed_strict_120fps_passed": report["strict_120fps_passed"],
        "replayed_visible_p95_passed": report["visible_p95_passed"],
        "replayed_foreground_continuous": report["foreground_continuous"],
        "rounds": [{"round": row["round"], **row["sequence_slots"]}
                   for row in report["trials"] if row["game"] == "sequence"],
    }
    print(json.dumps(result, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
