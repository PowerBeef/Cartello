"""Passive device checks for the isolated qualification workers.

Keep raw addresses, instruction values, PCM, Controller Pak bytes and pixels out
of the report. An event or digest match does not certify a game or a device.
"""

import hashlib
from collections import Counter, defaultdict, deque
from dataclasses import dataclass
from itertools import accumulate

# All device interfaces and presentation. Instruction and exception traces
# have their own small call windows and are not needed for a general replay.
PROBE = "126,0,0"
BLOCK = 256


@dataclass(frozen=True, slots=True)
class Event:
    kind: str
    field: int
    x: int
    y: int
    z: int

    @property
    def payload(self):
        return self.x, self.y, self.z


def scheduling(events):
    """Recognize SDK-style tasks only. Signal 0 requests a yield, signal 1
    at BREAK confirms it. A request alone never authorizes a second launch.
    """
    counts = Counter()
    current = yielded = None
    requested = intervening_audio = interrupt = False
    # A CPU can commit to requesting a yield while the SP is still
    # executing graphics and write the signal after the final BREAK.
    # Do not treat that as a yielded task, even after an IRQ and ACK.
    completed = completion_irq = completion_ack = False
    late = syncs = 0
    for e in events:
        if e.kind == "GO":
            if late:
                counts["late_to_audio" if e.x == 2 else "late_to_other"] += late
                late = 0
            completed = completion_irq = completion_ack = False
            if current:
                counts["start_without_break"] += 1
            if interrupt:
                counts["missing_sp_irq"] += 1
                interrupt = False
            current, requested = e, False
            if e.x == 1:
                if e.y & 1:
                    counts["resumed"] += 1
                    if not yielded:
                        counts["unpaired_resume"] += 1
                    elif yielded.z != e.z:
                        counts["changed_resume_pointer"] += 1
                    elif not intervening_audio:
                        counts["no_audio_between"] += 1
                    else:
                        counts["paired"] += 1
                else:
                    counts["graphics"] += 1
                    if yielded:
                        counts["replaced_yield"] += 1
                yielded = None
            elif e.x == 2:
                counts["audio"] += 1
                intervening_audio = True
            else:
                counts["other_start"] += 1
        elif e.kind == "SP" and not e.y and e.x & 0x600 == 0x400:
            if current and current.x == 1:
                if requested:
                    counts["duplicate_request"] += 1
                counts["requested"] += 1
                requested = True
            else:
                counts["request_outside_graphics"] += 1
                if completed:
                    counts["request_after_completion"] += 1
                    counts["request_after_irq"] += int(completion_irq)
                    counts["request_after_ack"] += int(completion_ack)
                    late += 1
                else:
                    counts["request_unclassified"] += 1
        elif e.kind == "BREAK":
            # SDK signal 2 denotes task completion. An arbitrary BREAK
            # or the yield signal alone cannot establish this.
            completed = bool(current and current.x == 1 and e.x & 4 and not e.x & 2)
            completion_irq = completion_ack = False
            if not current:
                counts["no_start"] += 1
            elif current.x == 1:
                if e.x & 2:
                    counts["confirmed"] += 1
                    if not requested:
                        counts["without_request"] += 1
                    yielded, intervening_audio = current, False
                elif requested:
                    counts["finished_first"] += 1
            if e.y:
                interrupt = True
                counts["interrupting_break"] += 1
            current = None
        elif e.kind == "IRQ" and e.x == 1:
            counts["break_irq" if interrupt else "other_sp_irq"] += 1
            if completed and interrupt:
                completion_irq = True
            interrupt = False
        elif e.kind == "ACK" and e.x == 1 and completion_irq:
            completion_ack = True
        elif e.kind == "SYNC":
            syncs += 1
            counts["sync"] += 1
        elif e.kind == "IRQ" and e.x == 32:
            if syncs:
                counts["dp_irq"] += 1
                syncs -= 1
            else:
                counts["extra_dp"] += 1
    counts.update(
        late_cutoff=late,
        task_cutoff=int(bool(current)),
        yield_cutoff=int(bool(yielded)),
        sp_irq_cutoff=int(interrupt),
        dp_cutoff=syncs,
    )
    return dict(+counts)


def color_targets(events):
    """Match the programmed VI origin to earlier color image bindings.

    A primitive can be fully clipped. A CPU store can change the image.
    Record exact descriptor matches separately from one-row offsets and
    from the IRQ order. Never infer a write from SetColorImage alone.
    """
    batches, references, latest = {}, {}, {}
    pending = deque()
    observed = Counter()
    header = None
    runs = []
    complete = -1
    for e in events:
        if header is not None:
            if e.field != header.field:
                raise ValueError("Target batch crosses fields")
            if len(runs) < header.x:
                if (
                    e.kind != "TARGET"
                    or e.z == 0
                    or e.y & ~0xF803FF
                    or (e.x > 0xFFFFFF and (e.x, e.y) != (0xFFFFFFFF, 0))
                    or runs
                    and runs[-1][:2] == (e.x, e.y)
                ):
                    raise ValueError("Malformed color image run")
                runs.append(e.payload)
                continue
            if (
                e.kind != "SYNC"
                or e.x != header.z
                or sum(r[2] for r in runs) != header.y
            ):
                raise ValueError("Missing or inconsistent target barrier")
            n = len(batches)
            batches[n] = tuple(runs)
            pending.append(n)
            observed["draws"] += header.y
            observed["runs"] += len(runs)
            observed["empty"] += int(not runs)
            observed["multiple"] += int(len(runs) > 1)
            for j, (addr, layout, _) in enumerate(runs):
                if addr == 0xFFFFFFFF:
                    observed["unknown_binding"] += 1
                elif layout >> 21 == 0:
                    latest[addr, 1 + (layout & 1023), layout >> 19 & 3] = (n, j)
            header, runs = None, []
        elif e.kind == "TARGETS":
            if e.x > e.y or e.x > 131072 or e.z & 1 or e.z < 2 * (e.y + 1):
                raise ValueError("Implausible color image count")
            header = e
        elif e.kind in ("TARGET", "SYNC"):
            raise ValueError("Missing target header")
        elif e.kind == "IRQ" and e.x == 32:
            if pending:
                complete = pending.popleft()
            else:
                observed["unpaired_irq"] += 1
        elif e.kind == "FIELD" and e.z in (2, 3) and e.y:
            observed["configured"] += 1
            match = latest.get(e.payload)
            if match is not None:
                n, j = match
                references[e.field] = (n, j, int(n <= complete))
                observed["exact"] += 1
                observed["after_irq" if n <= complete else "before_irq"] += 1
            else:
                stride = e.y * (2 if e.z == 2 else 4)
                if (e.x - stride, e.y, e.z) in latest:
                    observed["one_row"] += 1
                else:
                    observed["unattributed"] += 1
    if header is not None:
        raise ValueError("Unclosed target batch")
    observed["batches"] = len(batches)
    observed["pending"] = len(pending)
    return batches, references, dict(+observed)


def audio_sources(events):
    """Pair passive observations with the edges that produced them.

    An out-of-range guest pointer is an unavailable observation. The
    explicit sentinel must never count as agreement between workers.
    """
    task = False
    pending = None
    counts = Counter()
    for e in events:
        if pending:
            tag, size, field = pending
            if e.kind != tag or e.field != field:
                raise ValueError("Missing " + tag)
            if tag != "ASPW" and e.x == 0xFFFFFFFF and not (e.y or e.z):
                counts["unavailable"] += 1
            elif (
                e.x & 3
                or (size is not None and e.x != size)
                or (tag == "ASPW" and e.x & 7)
                or (tag != "ASPW" and e.x > 0x40000)
            ):
                raise ValueError("Malformed " + tag)
            counts[tag] += 1
            pending = None
        elif e.kind in ("ACMD", "AQUEUE", "ASPW"):
            raise ValueError("Unexpected " + e.kind)
        elif e.kind == "GO":
            task = e.x == 2
            if task:
                pending = "ACMD", None, e.field
        elif e.kind == "BREAK" and task:
            pending = "ASPW", None, e.field
            task = False
        elif e.kind == "AI":
            pending = "AQUEUE", e.y, e.field
        elif e.kind == "AL":
            if e.y > 2 or e.x & 3 or e.x > 0x3FFF8:
                raise ValueError("Malformed AI length read")
            counts["reads"] += 1
    if pending:
        raise ValueError("Missing " + pending[0])
    counts["in_flight"] = int(task)
    return dict(+counts)


def playback(descriptors, address_blocks, words, onset, starts):
    """Predict the AI word address sequence from accepted FIFO entries.

    Simulate the 8 KiB carry even across idle gaps and empty descriptors.
    Check every full address block and independently check the first nonzero
    word, including a first word in the trailing partial block.
    """
    cursor = carry = digest = failed = displaced = 0
    onset_ok = onset is None
    full = words // BLOCK * BLOCK
    for e in descriptors:
        if e.z > 1 or e.y > 0x3FFF8 or e.x > 0xFFFFFF or (e.x | e.y) & 7:
            raise ValueError("Malformed AI descriptor")
        if e.y == 0:
            continue
        start = (e.x + carry) & 0xFFFFFF
        if carry and cursor < words:
            displaced += 1
        end = cursor + e.y // 4
        if onset and cursor <= onset.x < end:
            onset_ok = onset.y == (start + 4 * (onset.x - cursor)) & 0xFFFFFF
        addr = start
        for index in range(cursor, min(end, full)):
            digest = (digest * 1099511628211 & 0xFFFFFFFFFFFFFFFF) ^ addr
            addr = (addr + 4) & 0xFFFFFF
            if (index + 1) % BLOCK == 0:
                block = address_blocks[index // BLOCK]
                failed += int((block.y << 32 | block.z) != digest)
                digest = 0
        cursor = end
        carry = 0 if (start + e.y) & 8191 else 8192
    pending = cursor - words
    # At most a running and one queued descriptor can remain at a cutoff.
    plausible = (
        0 <= pending <= sum(d.y // 4 for d in descriptors[-2:])
        and 0 <= len(descriptors) - starts <= 1
    )
    return {
        "words": words,
        "onset_word": onset.x if onset else None,
        "onset_field": onset.field if onset else None,
        "descriptors": len(descriptors),
        "empty": sum(d.y == 0 for d in descriptors),
        "queued": sum(d.z for d in descriptors),
        "starts": starts,
        "pending": pending,
        "bounded": plausible,
        "displaced": displaced,
        "address_blocks": full // BLOCK,
        "address_failures": failed,
        "onset_address": onset_ok,
        "trailing_words": words % BLOCK,
    }


def _unique(rows):
    items = {r.field: r.payload for r in rows}
    if len(items) != len(rows):
        raise ValueError("Duplicate field observation")
    return items


class Trace:
    def __init__(self, lines, raw):
        vi, polls, _ = raw
        n = len(vi)
        by_kind = defaultdict(list)
        events = []
        self.series = {}
        images = {}
        fingerprint = hashlib.sha256()
        for line in lines:
            parts = line.split()
            if not parts:
                continue
            if parts[0] == "IMAGE":
                if len(parts) != 5 or len(parts[4]) != 16:
                    raise ValueError("Malformed display observation")
                _, f, w, h, value = parts
                field, w, h, value = int(f), int(w), int(h), int(value, 16)
                if (
                    not 0 <= field < n
                    or field in images
                    or not 8 <= w <= 640
                    or not 6 <= h <= 576
                    or not 0 <= value < 1 << 64
                ):
                    raise ValueError("Invalid display observation")
                images[field] = w, h, value
            elif parts[0] == "E":
                if len(parts) not in (13, 23):
                    raise ValueError("Malformed device event")
                e = Event(parts[1], int(parts[2]), *map(int, parts[10:13]))
                if not 0 <= e.field < n or any(not 0 <= x < 1 << 32 for x in e.payload):
                    raise ValueError("Out-of-range device event")
                events.append(e)
                by_kind[e.kind].append(e)
                fingerprint.update((line + "\n").encode())
        # GPU callbacks can be delivered out of order. Only the producer
        # field and exact RGB hash identify a scanout.
        for item in sorted(images.items()):
            fingerprint.update(repr(item).encode())
        self.series["IMAGE"] = images
        for name in ("FIELD", "MODE", "AREA", "TAIL"):
            if [e.field for e in by_kind[name]] != list(range(n)) or not n:
                raise ValueError("Missing or reordered " + name)
        for name in ("FIELD", "MODE", "AREA", "TAIL", "WINDOW", "SUPPORT"):
            self.series[name] = _unique(by_kind[name])
        for i, row in enumerate(vi):
            regs = self.series["FIELD"][i]
            serrate = (self.series["MODE"][i][0] >> 6) & 1
            if tuple(map(int, row[:4])) != (*regs, serrate):
                raise ValueError("VI event mismatch")
        if [e.x for e in by_kind["TAIL"]] != list(
            accumulate(int(row[4]) for row in vi)
        ):
            raise ValueError("AI cursor mismatch")
        if [(e.field, e.x) for e in by_kind["POLL"]] != [
            (int(f), int(k)) for f, k, _ in polls
        ]:
            raise ValueError("Input cursor mismatch")
        words = by_kind["TAIL"][-1].x
        onset = by_kind["ONSET"]
        if len(onset) > 1 or onset and onset[0].x >= words:
            raise ValueError("Invalid audio onset")
        active = words - onset[0].x if onset else 0
        for name, length in (("PCM", words), ("ADDR", words), ("ACTIVE", active)):
            if len(by_kind[name]) != length // BLOCK or any(
                e.x != k * BLOCK for k, e in enumerate(by_kind[name], 1)
            ):
                raise ValueError("Missing or reordered " + name)
        for name in (
            "PI",
            "PI_OUT",
            "PIO",
            "AI",
            "AR",
            "AL",
            "ACMD",
            "ASPW",
            "AQUEUE",
            "ONSET",
            "GO",
            "BREAK",
            "SYNC",
            "PCM",
            "ADDR",
            "ACTIVE",
        ):
            self.series[name] = {i: e.payload for i, e in enumerate(by_kind[name])}
        audio = playback(
            by_kind["AI"],
            by_kind["ADDR"],
            words,
            onset[0] if onset else None,
            sum(e.x == 4 for e in by_kind["IRQ"]),
        )
        batches, references, targets = color_targets(events)
        self.series["bindings"] = batches
        self.series["origin_source"] = references
        self.summary = {
            "targets": targets,
            "fingerprint": fingerprint.hexdigest(),
            "tasks": scheduling(events),
            "audio_sources": audio_sources(events),
            "audio": audio,
            "pictures": len(images),
            "fields": n,
            "polls": len(polls),
            "unique_origins": len({e.x for e in by_kind["FIELD"]}),
            "interlaced": sum(bool(e.x & 64) for e in by_kind["MODE"]),
        }
        self.series["scan"] = {
            i: self.series["FIELD"][i]
            + self.series["MODE"][i]
            + self.series["AREA"][i]
            + support
            for i, support in self.series["SUPPORT"].items()
        }


def differences(a, b):
    """Ordinal for device events, production field for display readback.

    No time warping, frame duplication or omission of black images. Keep a
    second count where a signal is present to expose all-silence agreements.
    """
    result = {}
    for name, left in a.series.items():
        right = b.series[name]
        shared = left.keys() & right.keys()
        first = min(
            (k for k in left.keys() | right.keys() if left.get(k) != right.get(k)),
            default=None,
        )
        summary = {
            "a": len(left),
            "b": len(right),
            "common": len(shared),
            "equal": sum(left[k] == right[k] for k in shared),
            "first": first,
        }
        if name in ("ACTIVE", "PCM", "IMAGE", "WINDOW", "SUPPORT", "scan"):
            start = -1 if name == "IMAGE" else -2
            signal = [
                k for k in shared if any(left[k][start:]) or any(right[k][start:])
            ]
            summary.update(
                signal=len(signal),
                signal_equal=sum(left[k] == right[k] for k in signal),
            )
        result[name] = summary
    # Endpoint mode, RDRAM support rows and parity are necessary context,
    # not a reconstruction of coverage, per-line latches or hidden bits.
    x, y = a.series, b.series
    shared = x["scan"].keys() & y["scan"].keys() & x["IMAGE"].keys() & y["IMAGE"].keys()
    visible = [
        k
        for k in shared
        if x["scan"][k] == y["scan"][k] and (x["IMAGE"][k][-1] or y["IMAGE"][k][-1])
    ]
    result["conditional"] = {
        "lit": len(visible),
        "equal": sum(x["IMAGE"][k] == y["IMAGE"][k] for k in visible),
        "first": min(
            (k for k in visible if x["IMAGE"][k] != y["IMAGE"][k]), default=None
        ),
    }
    return result
