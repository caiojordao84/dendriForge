#!/usr/bin/env python3
"""Phase 4.2 cross-bank audit orchestrator and Portuguese report generator.

Runs native oracle baselines, CodeStudio source-only tests, ST BoardVm contract
tests, modular `dendri import-dir` + `dendri validate` checks, and the full
Rust per-file audit across CPP, MicroPython, and Structured Text banks without
modifying any bank source files or production crates.
"""

from __future__ import annotations

import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import tempfile
import threading
import time
from collections import defaultdict

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS_DIR = ROOT / "docs/scripts"
REPORT_PATH = SCRIPTS_DIR / "resultados-4.2.md"
AUDIT_BIN = ROOT / "target/debug/examples/phase42_audit"
DENDRI_BIN = ROOT / "target/debug/dendri"
TC6_SCHEMA = Path("/tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd")

HANG_TIMEOUT_SEC = 8.0


def clean_env() -> dict[str, str]:
    """Return environment with Python bytecode caching disabled."""
    env = dict(os.environ)
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    return env


def run_cmd(cmd: list[str], timeout: float = 180.0) -> tuple[int, str, str, float]:
    """Execute a subprocess and capture exit code, stdout, stderr, and elapsed seconds."""
    t0 = time.monotonic()
    try:
        proc = subprocess.run(
            cmd,
            cwd=ROOT,
            env=clean_env(),
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
        return proc.returncode, proc.stdout, proc.stderr, time.monotonic() - t0
    except subprocess.TimeoutExpired as exc:
        out = exc.stdout.decode("utf-8", errors="replace") if isinstance(exc.stdout, bytes) else (exc.stdout or "")
        err = exc.stderr.decode("utf-8", errors="replace") if isinstance(exc.stderr, bytes) else (exc.stderr or "")
        return 124, out, err, time.monotonic() - t0


def tool_version(cmd: list[str]) -> str:
    """Capture a one-line version string for an external toolchain binary."""
    if shutil.which(cmd[0]) is None and not Path(cmd[0]).exists():
        return "não instalado"
    rc, out, err, _ = run_cmd(cmd, timeout=15.0)
    text = (out or err).strip().splitlines()
    if rc == 0 and text:
        return text[0].strip()
    return f"erro (exit {rc})"


def stream_stderr_worker(pipe, q: queue.Queue[str | None]) -> None:
    """Read stderr lines into a queue without blocking the watchdog loop."""
    try:
        for line in iter(pipe.readline, ""):
            q.put(line)
    finally:
        q.put(None)


def read_tsv(path: Path) -> list[dict[str, str]]:
    """Parse an unquoted UTF-8 TSV file whose fields never contain tabs or newlines."""
    if not path.exists():
        return []
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines:
        return []
    headers = lines[0].split("\t")
    rows: list[dict[str, str]] = []
    for raw in lines[1:]:
        if not raw:
            continue
        cols = raw.split("\t")
        if len(cols) < len(headers):
            cols.extend([""] * (len(headers) - len(cols)))
        rows.append(dict(zip(headers, cols)))
    return rows


def run_audit_with_hang_recovery(tsv_path: Path, skip_path: Path) -> list[dict[str, str]]:
    """Run the compiled Rust phase42_audit binary, isolating any hanging files."""
    rc, out, err, _ = run_cmd([str(AUDIT_BIN), "--list"], timeout=30.0)
    if rc != 0:
        raise RuntimeError(f"phase42_audit --list failed ({rc}): {err or out}")

    targets_meta: dict[str, tuple[str, str, str, str, str, str]] = {}
    all_rels: list[str] = []
    for raw_line in out.splitlines():
        parts = raw_line.split("\t")
        if len(parts) != 7:
            continue
        bank, kind, case_id, variant, rel_path, lang, profile = parts
        targets_meta[rel_path] = (bank, kind, case_id, variant, lang, profile)
        all_rels.append(rel_path)

    completed_rels: set[str] = set()
    if tsv_path.exists():
        tsv_path.unlink()
    skip_path.write_text("", encoding="utf-8")

    attempt = 0
    while len(completed_rels) < len(all_rels):
        attempt += 1
        cmd = [str(AUDIT_BIN), "--trace", "--skip-file", str(skip_path)]
        if attempt > 1 or tsv_path.exists():
            cmd.append("--append")
        cmd.append(str(tsv_path))

        proc = subprocess.Popen(
            cmd,
            cwd=ROOT,
            env=clean_env(),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        q: queue.Queue[str | None] = queue.Queue()
        t = threading.Thread(target=stream_stderr_worker, args=(proc.stderr, q), daemon=True)
        t.start()

        last_started: str | None = None
        last_activity = time.monotonic()
        hung_rel: str | None = None

        while True:
            try:
                line = q.get(timeout=0.25)
                if line is None:
                    break
                last_activity = time.monotonic()
                s = line.strip()
                if s.startswith("START "):
                    parts = s.split(" ", 2)
                    if len(parts) == 3:
                        last_started = parts[2]
            except queue.Empty:
                if proc.poll() is not None:
                    # Drain any remaining queued stderr messages
                    while not q.empty():
                        rem = q.get_nowait()
                        if rem and rem.strip().startswith("START "):
                            parts = rem.strip().split(" ", 2)
                            if len(parts) == 3:
                                last_started = parts[2]
                    break
                if (time.monotonic() - last_activity) > HANG_TIMEOUT_SEC and last_started:
                    hung_rel = last_started
                    proc.kill()
                    proc.wait()
                    break

        t.join(timeout=1.0)
        if proc.stderr:
            proc.stderr.close()

        # Sync completed rel_paths already written to TSV
        for row in read_tsv(tsv_path):
            completed_rels.add(row["rel_path"])

        if hung_rel and hung_rel not in completed_rels:
            print(f"[4.2] Isolated frontend hang (> {HANG_TIMEOUT_SEC:.0f}s): {hung_rel}", flush=True)
            bank, kind, case_id, variant, lang, profile = targets_meta[hung_rel]
            hang_row = [
                bank, kind, case_id, variant, hung_rel, lang, profile,
                "hang", "TIMEOUT", "ERR_HANG", "0", "0", "",
                f"frontend hung (> {HANG_TIMEOUT_SEC:.0f}s) during parse/validate/roundtrip",
                "", "0", "0", "0", "BLOCKED", "BLOCKED",
                "BLOCKED", "BLOCKED", "BLOCKED", "BLOCKED",
                "TIMEOUT", "0.0", "0", "0",
            ]
            with tsv_path.open("a", encoding="utf-8") as fh:
                fh.write("\t".join(hang_row) + "\n")
            completed_rels.add(hung_rel)

        # Update skip_file before next loop iteration if more targets remain
        if len(completed_rels) < len(all_rels):
            skip_path.write_text("\n".join(sorted(completed_rels)) + "\n", encoding="utf-8")
        if proc.returncode not in (0, None) and not hung_rel and len(completed_rels) < len(all_rels):
            raise RuntimeError(f"phase42_audit exited {proc.returncode} unexpectedly")

    return read_tsv(tsv_path)


def run_modular_import_checks() -> list[dict[str, str]]:
    """Run `dendri import-dir` + `dendri validate` on multi-file folders in CPP and MPY."""
    dirs: list[tuple[str, str, Path, str | None]] = [
        ("cpp", "CPP-018", SCRIPTS_DIR / "cpp/CPP-018", None),
        ("cpp", "CPP-025", SCRIPTS_DIR / "cpp/CPP-025", None),
        ("cpp", "CPP-026", SCRIPTS_DIR / "cpp/CPP-026", None),
        ("cpp", "CPP-027", SCRIPTS_DIR / "cpp/CPP-027", None),
        ("cpp", "CPP-027/sketch", SCRIPTS_DIR / "cpp/CPP-027/sketch", "arduino-uno-r3"),
    ]
    for case_dir in sorted((SCRIPTS_DIR / "micropython").glob("MPY-*")):
        py_files = [p for p in case_dir.rglob("*.py") if "__pycache__" not in p.parts]
        if len(py_files) >= 2:
            board = "raspberry-pi-pico" if any("pico" in p.name for p in py_files) else None
            dirs.append(("micropython", case_dir.name, case_dir, board))

    results: list[dict[str, str]] = []
    with tempfile.TemporaryDirectory(prefix="dendri-42-import-") as tmpdir:
        tmp = Path(tmpdir)
        for idx, (bank, label, dpath, board) in enumerate(dirs):
            out_toml = tmp / f"mod_{idx}.toml"
            cmd = [str(DENDRI_BIN), "import-dir", str(dpath), "--out", str(out_toml)]
            if board:
                cmd.extend(["--board", board])
            rc, out, err, _ = run_cmd(cmd, timeout=10.0)
            rel_dir = dpath.relative_to(SCRIPTS_DIR).as_posix()
            if rc == 124:
                results.append({
                    "bank": bank, "case": label, "dir": rel_dir,
                    "import_status": "TIMEOUT", "validate_status": "BLOCKED",
                    "detail": "import-dir excedeu 10s (loop infinito)",
                })
                continue
            if rc != 0:
                msg_lines = [ln.strip() for ln in (err or out).splitlines() if ln.strip()]
                detail = msg_lines[0] if msg_lines else f"exit {rc}"
                results.append({
                    "bank": bank, "case": label, "dir": rel_dir,
                    "import_status": "FAIL", "validate_status": "BLOCKED",
                    "detail": detail[:160],
                })
                continue
            rc_v, out_v, err_v, _ = run_cmd(
                [str(DENDRI_BIN), "validate", str(out_toml), "--report"],
                timeout=10.0,
            )
            val_lines = [ln.strip() for ln in (out_v or err_v).splitlines() if ln.strip()]
            results.append({
                "bank": bank, "case": label, "dir": rel_dir,
                "import_status": "PASS",
                "validate_status": "PASS" if rc_v == 0 else ("TIMEOUT" if rc_v == 124 else "FAIL"),
                "detail": (val_lines[0] if val_lines else f"exit {rc_v}")[:160],
            })
    return results


def normalize_message(stage: str, diag_code: str, message: str) -> str:
    """Group noisy identifier-specific diagnostics into root-cause buckets."""
    if stage == "hang":
        return "Loop infinito / timeout no frontend"
    if "`=`" in message and "initializer" not in message and "for" not in message:
        pass
    msg = re.sub(r"`[^`]+`", "`<X>`", message)
    msg = re.sub(r"\s+", " ", msg).strip()
    return f"{diag_code}: {msg}"


def md_link(label: str, path_from_root: str, line: str = "0") -> str:
    """Render a relative Markdown link anchored from `docs/scripts/`."""
    rel = Path(ROOT / path_from_root).relative_to(SCRIPTS_DIR).as_posix()
    if line and line != "0":
        return f"[{label}]({rel}#L{line})"
    return f"[{label}]({rel})"


def fmt_pct(num: int, den: int) -> str:
    if den == 0:
        return "0/0 (0.0%)"
    return f"{num}/{den} ({(100.0 * num / den):.1f}%)"


def short_cell(val: str) -> str:
    if val in ("PASS", "BLOCKED", "FOREIGN_BLOCKED", "SKIP", "FAIL", "TIMEOUT", "PANIC"):
        return {
            "PASS": "PASS",
            "BLOCKED": "—",
            "FOREIGN_BLOCKED": "F_BLK",
            "SKIP": "SKIP",
            "FAIL": "FAIL",
            "TIMEOUT": "TIMEOUT",
            "PANIC": "PANIC",
        }[val]
    head = val.split(":", 2)
    if len(head) >= 2:
        return f"{head[0]} ({head[1]})"
    return val[:40]


def verify_markdown_links(md_path: Path) -> list[str]:
    """Return any broken relative links inside the generated Markdown file."""
    text = md_path.read_text(encoding="utf-8")
    broken: list[str] = []
    for match in re.finditer(r"\[[^\]]+\]\(([^)#]+)(?:#[^)]+)?\)", text):
        target = match.group(1)
        if target.startswith(("http://", "https://")):
            continue
        resolved = (md_path.parent / target).resolve()
        if not resolved.exists():
            broken.append(target)
    return broken


def build_report(
    versions: dict[str, str],
    baselines: list[tuple[str, str, int, float, str]],
    import_results: list[dict[str, str]],
    rows: list[dict[str, str]],
) -> str:
    """Render the full Phase 4.2 Markdown audit report in Portuguese."""
    lines: list[str] = []
    add = lines.append

    add("# Fase 4.2 · Auditoria Cruzada Completa dos Três Bancos (`C++`, `MicroPython` e `ST`)")
    add("")
    add(
        "Medição sistemática dos **81 cenários industriais** (`CPP-001..027`, `MPY-001..027` e "
        "`ST-001..027` nas vistas `ST`, `LD` e `SFC`), além das sondas lexicais, negativas e de "
        "fronteira, sem alterar os scripts de origem nem os *crates* dos frontends. Este levantamento "
        "alimenta diretamente as correções da **Fase 4.3** antes da reexecução final da matriz na **Fase 4.4**."
    )
    add("")

    # 1. Toolchain & Baselines
    add("## 1. Ambiente, *Toolchains* e Oráculos Nativos (Linha de Base 4.1)")
    add("")
    add("| Ferramenta | Versão / Estado |")
    add("|---|---|")
    for k, v in versions.items():
        add(f"| {k} | `{v}` |")
    add("")
    add("| Verificação de Linha de Base | Estado | Duração | Resumo |")
    add("|---|---|---|---|")
    for name, cmd_str, rc, dt, summary in baselines:
        st = "PASS" if rc == 0 else f"FAIL ({rc})"
        add(f"| {name} (`{cmd_str}`) | **{st}** | {dt:.2f}s | {summary} |")
    add("")

    # 2. Cross-bank summary matrix
    case_rows = [r for r in rows if r["kind"] == "case"]
    probe_rows = [r for r in rows if r["kind"] != "case"]

    slices: list[tuple[str, list[dict[str, str]]]] = [
        ("C++ — todas as variantes (`CPP-*/*.cpp`, `.ino`)", [r for r in case_rows if r["bank"] == "cpp"]),
        ("C++ — portátil (`mcu-agnostic`)", [r for r in case_rows if r["bank"] == "cpp" and r["variant"] == "mcu-agnostic"]),
        ("C++ — placas (`arduino`, `esp32`, `sketch`)", [r for r in case_rows if r["bank"] == "cpp" and r["variant"] in ("arduino", "esp32", "sketch")]),
        ("MicroPython — todos os módulos (`MPY-*/*.py`)", [r for r in case_rows if r["bank"] == "micropython"]),
        ("MicroPython — núcleo (`module`)", [r for r in case_rows if r["bank"] == "micropython" and r["variant"] == "module"]),
        ("MicroPython — *entry points* (`main`, `pico`)", [r for r in case_rows if r["bank"] == "micropython" and r["variant"] in ("main", "pico")]),
        ("ST — núcleo textual (`st/*.st`)", [r for r in case_rows if r["bank"] == "st" and r["variant"] == "st"]),
        ("ST — espelho Ladder (`ld/*.ladder`)", [r for r in case_rows if r["bank"] == "st" and r["variant"] == "ladder"]),
        ("ST — espelho SFC (`sfc/*.sfc`)", [r for r in case_rows if r["bank"] == "st" and r["variant"] == "sfc"]),
    ]

    add("## 2. Resumo Executivo e Matriz Cruzada 4×4 (12/16 Células Ativas)")
    add("")
    add(
        "Cada linha mede o total de ficheiros que completam com êxito: **Parse** → **Validação ASL** → "
        "**TOML `0.0.1`** (gravação, reabertura, idempotência e revalidação) → **Self Round-trip** → "
        "tradução cruzada com reimportação e revalidação para **C++**, **MicroPython**, **ST** e **Rust HAL**. "
        "O termómetro desmascarado distingue `PASS_NATIVE` (`F0 = 0`, sem contratos), `PASS_CONTRACT` (`F0 = 0`, por contrato de utilidade) "
        "e `PASS_WITH_F0` (execução aprovada à custa de nós `Foreign` F0). As 4 células com origem escrita à mão em **Rust HAL** ficam reservadas para a etapa `4.1d`."
    )
    add("")
    add("| Recorte | Ficheiros | Parse | Validate | TOML 0.0.1 | Self RT | Nativos (`PASS_NATIVE`) | Contratos (`PASS_CONTRACT`) | Mascarados (`PASS_WITH_F0`) | F0 (% médio bytes) | → C++ | → MPY | → ST | → Rust HAL |")
    add("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for label, sub in slices:
        n = len(sub)
        n_parse = sum(1 for r in sub if r["stage"] not in ("io", "parse", "hang", "panic"))
        n_val = sum(1 for r in sub if r["stage"] not in ("io", "parse", "validate", "hang", "panic"))
        n_toml = sum(1 for r in sub if r["toml"] == "PASS")
        n_self = sum(1 for r in sub if r["self_rt"] == "PASS")
        n_native = sum(1 for r in sub if r.get("classification") == "PASS_NATIVE")
        n_contract = sum(1 for r in sub if r.get("classification") == "PASS_CONTRACT")
        n_masked = sum(1 for r in sub if r.get("classification") == "PASS_WITH_F0")
        avg_f0_pct = (
            sum(float(r.get("foreign_bytes_pct") or 0.0) for r in sub if r["status"] == "PASS") / n_self
            if n_self
            else 0.0
        )
        n_cpp = sum(1 for r in sub if r["to_cpp"] == "PASS")
        n_mpy = sum(1 for r in sub if r["to_mpy"] == "PASS")
        n_st = sum(1 for r in sub if r["to_st"] == "PASS")
        n_rs = sum(1 for r in sub if r["to_rust"] == "PASS")
        add(
            f"| {label} | {n} | {fmt_pct(n_parse, n)} | {fmt_pct(n_val, n)} | "
            f"{fmt_pct(n_toml, n)} | {fmt_pct(n_self, n)} | {fmt_pct(n_native, n)} | "
            f"{fmt_pct(n_contract, n)} | {fmt_pct(n_masked, n)} | {avg_f0_pct:.1f}% | "
            f"{fmt_pct(n_cpp, n)} | {fmt_pct(n_mpy, n)} | {fmt_pct(n_st, n)} | {fmt_pct(n_rs, n)} |"
        )
    add("")

    # Case-level summary (81 scenarios: how many cases have at least one variant vs all variants passing)
    add("### Cobertura agregada por cenário (`001..027`)")
    add("")
    for bank, label in (("cpp", "C++ (`CPP-001..027`)"), ("micropython", "MicroPython (`MPY-001..027`)"), ("st", "ST (`ST-001..027` ST/LD/SFC)")):
        by_case: dict[str, list[dict[str, str]]] = defaultdict(list)
        for r in case_rows:
            if r["bank"] == bank:
                by_case[r["case_id"]].append(r)
        total_c = len(by_case)
        all_ok = sum(1 for items in by_case.values() if all(i["status"] == "PASS" for i in items))
        any_ok = sum(1 for items in by_case.values() if any(i["status"] == "PASS" for i in items))
        all_native = sum(1 for items in by_case.values() if all(i.get("classification") == "PASS_NATIVE" for i in items))
        any_masked = sum(1 for items in by_case.values() if any(i.get("classification") == "PASS_WITH_F0" for i in items))
        any_parse = sum(1 for items in by_case.values() if any(i["stage"] not in ("io", "parse", "hang", "panic") for i in items))
        add(
            f"- **{label}:** parse em {any_parse}/{total_c} cenários; `Self RT` completo em todos os ficheiros em **{all_ok}/{total_c}** "
            f"({any_ok}/{total_c} com pelo menos 1 variante verde; **`PASS_NATIVE` integral em {all_native}/{total_c}**, com F0 mascarado em {any_masked}/{total_c})."
        )
    add("")

    # 3. Lexical, negative and boundary probes
    add("## 3. Sondas Lexicais, Negativas e de Fronteira")
    add("")
    probe_groups: list[tuple[str, str, list[dict[str, str]]]] = [
        ("C++ `lexical/`", "Espera-se que o lexer/parser avalie tokens lexicais C++ (ou marque falha esperada de parser)", [r for r in probe_rows if r["bank"] == "cpp" and r["kind"] == "lexical"]),
        ("C++ `negative/`", "Espera-se rejeição diagnóstica pelo frontend C++", [r for r in probe_rows if r["bank"] == "cpp" and r["kind"] == "negative"]),
        ("MicroPython `lexical/`", "Sondas do léxico MicroPython 1.29", [r for r in probe_rows if r["bank"] == "micropython" and r["kind"] == "lexical"]),
        ("MicroPython `negative/`", "Espera-se rejeição diagnóstica pelo frontend MicroPython", [r for r in probe_rows if r["bank"] == "micropython" and r["kind"] == "negative"]),
        ("ST `ST-*/st/probe_*.st`", "Sondas isoladas de dialeto e capacidade (IEC Ed.3/Ed.4)", [r for r in probe_rows if r["bank"] == "st" and r["variant"] == "probe"]),
        ("ST `exceptions/`", "Sondas de divergência DendriForge vs RuSTy", [r for r in probe_rows if r["bank"] == "st" and r["variant"] == "exception"]),
    ]
    add("| Grupo de Sondas | Ficheiros | Aceites (`PASS`) | Rejeitados (`FAIL`) | Hang (`TIMEOUT`) | Observação |")
    add("|---|---:|---:|---:|---:|---|")
    for gname, desc, sub in probe_groups:
        n = len(sub)
        n_pass = sum(1 for r in sub if r["status"] == "PASS")
        n_fail = sum(1 for r in sub if r["status"] == "FAIL")
        n_hang = sum(1 for r in sub if r["status"] == "TIMEOUT")
        add(f"| {gname} | {n} | {n_pass} | {n_fail} | {n_hang} | {desc} |")
    add("")

    unexpected_neg = [r for r in probe_rows if r["kind"] == "negative" and r["status"] == "PASS"]
    if unexpected_neg:
        add("> [!WARNING]")
        add("> **Sondas negativas inesperadamente aceites:**")
        for r in unexpected_neg:
            add(f"> - {md_link(r['rel_path'], r['rel_path'])} passou até `Self RT` (`foreigns={r['foreigns']}`).")
        add("")

    # 4. Modular import-dir & CodeStudio
    add("## 4. Importação Modular (`dendri import-dir`) e CodeStudio (`source-only`)")
    add("")
    n_imp_ok = sum(1 for item in import_results if item["import_status"] == "PASS")
    n_val_ok = sum(1 for item in import_results if item["validate_status"] == "PASS")
    add(f"- **`dendri import-dir` nos diretórios multi-ficheiro:** **{n_imp_ok}/{len(import_results)}** importados, **{n_val_ok}/{len(import_results)}** validados sem erros.")
    codestudio_row = next((b for b in baselines if "CodeStudio" in b[0]), None)
    if codestudio_row:
        add(f"- **CodeStudio (`source-only`):** `{'PASS' if codestudio_row[2] == 0 else 'FAIL'}` ({codestudio_row[4]}).")
    add("")
    add("| Banco | Diretório | `import-dir` | `dendri validate` | Detalhe |")
    add("|---|---|---|---|---|")
    for item in import_results:
        add(
            f"| {item['bank']} | [{item['dir']}]({item['dir']}) | "
            f"**{item['import_status']}** | {item['validate_status']} | `{item['detail']}` |"
        )
    add("")

    # 5. Root causes prioritized for Phase 4.3
    add("## 5. Causas-Raiz Priorizadas para a Fase 4.3")
    add("")
    add(
        "Agrupamento dos bloqueios nos **ficheiros de casos (`CPP-*`, `MPY-*`, `ST-*`)** por "
        "banco, etapa da primeira falha e padrão de diagnóstico, ordenados por impacto decrescente."
    )
    add("")

    buckets: dict[tuple[str, str, str], list[dict[str, str]]] = defaultdict(list)
    for r in case_rows:
        if r["status"] != "PASS":
            pat = normalize_message(r["stage"], r["diag_code"], r["message"])
            buckets[(r["bank"], r["stage"], pat)].append(r)

    sorted_buckets = sorted(buckets.items(), key=lambda kv: (-len(kv[1]), kv[0][0], kv[0][1], kv[0][2]))
    add("| # | Banco | Etapa | Ficheiros | Cenários | Diagnóstico Agrupado | Exemplo (`ficheiro:linha`) |")
    add("|---:|---|---|---:|---:|---|---|")
    for idx, ((bank, stage, pat), items) in enumerate(sorted_buckets[:30], start=1):
        cases = sorted({i["case_id"] for i in items})
        case_preview = ", ".join(cases[:6]) + (f" (+{len(cases) - 6})" if len(cases) > 6 else "")
        ex = items[0]
        ex_link = md_link(f"{Path(ex['rel_path']).name}:{ex['line']}", ex["rel_path"], ex["line"])
        pat_esc = (pat[:140] + "…") if len(pat) > 140 else pat
        pat_esc = pat_esc.replace("|", "\\|")
        add(
            f"| {idx} | {bank} | `{stage}` | {len(items)} | {len(cases)} ({case_preview}) | "
            f"`{pat_esc}` | {ex_link} |"
        )
    add("")

    # Also summarize cross-language export blockers for files that DID pass self/toml
    cross_buckets: dict[tuple[str, str], list[dict[str, str]]] = defaultdict(list)
    for r in case_rows:
        if r["toml"] == "PASS":
            for tgt in ("to_cpp", "to_mpy", "to_st", "to_rust"):
                val = r[tgt]
                if val != "PASS":
                    norm_val = re.sub(r"`[^`]+`", "`<X>`", val)
                    norm_val = (norm_val[:140] + "…") if len(norm_val) > 140 else norm_val
                    cross_buckets[(tgt, norm_val)].append(r)
    if cross_buckets:
        add("### Divergências na matriz cruzada após `TOML 0.0.1` válido")
        add("")
        add("| Destino | Ocorrências | Banco(s) | Diagnóstico / Estado | Exemplo |")
        add("|---|---:|---|---|---|")
        for (tgt, val), items in sorted(cross_buckets.items(), key=lambda kv: (-len(kv[1]), kv[0][0], kv[0][1]))[:25]:
            banks = "/".join(sorted({i["bank"] for i in items}))
            ex = items[0]
            val_esc = val.replace("|", "\\|")
            add(f"| `{tgt}` | {len(items)} | {banks} | `{val_esc}` | {md_link(ex['case_id'] + '/' + ex['variant'], ex['rel_path'])} |")
        add("")

    # 6. Detailed per-bank tables (condensed by file for all 3 banks)
    add("## 6. Tabelas Detalhadas por Banco")
    add("")
    for bank_key, heading in (
        ("cpp", "### 6.1 Banco C++ (`CPP-001..027`)"),
        ("micropython", "### 6.2 Banco MicroPython (`MPY-001..027`)"),
        ("st", "### 6.3 Banco Structured Text (`ST-001..027`: ST, LD e SFC)"),
    ):
        add(heading)
        add("")
        add("| Caso | Variante | Ficheiro | Etapa | Estado | Class. | Diagnóstico (`linha:col`) | F0 (nós / %) | TOML | Self RT | → C++ | → MPY | → ST | → Rust |")
        add("|---|---|---|---|---|---|---|---:|:---:|:---:|:---:|:---:|:---:|:---:|")
        for r in [x for x in case_rows if x["bank"] == bank_key]:
            flink = md_link(Path(r["rel_path"]).name, r["rel_path"], r["line"])
            if r["status"] == "PASS":
                diag = "OK"
            else:
                loc = f"{r['line']}:{r['col']}" if r["line"] != "0" else "-"
                msg_short = r["message"][:55].replace("|", "\\|")
                diag = f"`{r['diag_code']}` ({loc}): {msg_short}"
            cls = r.get("classification") or r["status"]
            f0_cell = f"{r['foreigns']} ({r.get('foreign_bytes_pct', '0.0')}%)"
            add(
                f"| {r['case_id']} | {r['variant']} | {flink} | `{r['stage']}` | **{r['status']}** | `{cls}` | "
                f"{diag} | {f0_cell} | {r['toml']} | {r['self_rt']} | "
                f"{short_cell(r['to_cpp'])} | {short_cell(r['to_mpy'])} | {short_cell(r['to_st'])} | {short_cell(r['to_rust'])} |"
            )
        add("")

    # 7. Reproduction commands
    add("## 7. Reprodução")
    add("")
    add("```sh")
    add("PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/phase42_audit.py")
    add("cargo +1.100.0 run --offline --locked -p dendri-sync --example phase42_audit -- --list")
    add("cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts")
    add("cargo +1.100.0 test --offline --locked -p dendri-editor project_code_is_editable_translatable_and_saved_before_simulation")
    add("```")
    add("")

    return "\n".join(lines)


def main() -> None:
    versions = {
        "Git HEAD": tool_version(["git", "rev-parse", "--short", "HEAD"]),
        "Rust (`rustc`)": tool_version(["rustc", "--version"]),
        "Cargo": tool_version(["cargo", "--version"]),
        "Host C++ (`g++`)": tool_version(["g++", "--version"]),
        "Python 3": tool_version(["python3", "--version"]),
        "MicroPython": tool_version(["micropython", "--version"]),
        "RuSTy (`plc`)": tool_version(["plc", "--version"]),
        "Arduino CLI": tool_version(["arduino-cli", "version"]),
    }

    print("[4.2] Building dendri CLI and phase42_audit example...", flush=True)
    rc, out, err, dt = run_cmd(
        ["cargo", "+1.100.0", "build", "--offline", "--locked", "-p", "dendri-cli", "--bin", "dendri"],
        timeout=300.0,
    )
    if rc != 0:
        raise SystemExit(f"Failed to build dendri CLI:\n{err or out}")
    rc, out, err, dt = run_cmd(
        ["cargo", "+1.100.0", "build", "--offline", "--locked", "-p", "dendri-sync", "--example", "phase42_audit"],
        timeout=300.0,
    )
    if rc != 0:
        raise SystemExit(f"Failed to build phase42_audit:\n{err or out}")

    baselines: list[tuple[str, str, int, float, str]] = []

    print("[4.2] Running C++ native oracles...", flush=True)
    rc, out, err, dt = run_cmd(["python3", "docs/scripts/cpp/oracles/run.py"], timeout=300.0)
    cpp_summary = [ln.strip() for ln in out.splitlines() if ln.strip()][-1] if out.strip() else "sem saída"
    baselines.append(("Oráculos C++ (`4.1a`)", "python3 docs/scripts/cpp/oracles/run.py", rc, dt, cpp_summary[:110]))

    print("[4.2] Running MicroPython native oracles...", flush=True)
    rc, out, err, dt = run_cmd(["python3", "docs/scripts/micropython/oracles/run.py"], timeout=300.0)
    mpy_summary = [ln.strip() for ln in out.splitlines() if ln.strip()][-1] if out.strip() else "sem saída"
    baselines.append(("Oráculos MicroPython (`4.1b`)", "python3 docs/scripts/micropython/oracles/run.py", rc, dt, mpy_summary[:110]))

    print("[4.2] Running ST native oracles...", flush=True)
    st_cmd = ["python3", "docs/scripts/st/oracles/run.py"]
    if TC6_SCHEMA.exists():
        st_cmd.extend(["--tc6-schema", str(TC6_SCHEMA)])
    rc, out, err, dt = run_cmd(st_cmd, timeout=300.0)
    st_summary = [ln.strip() for ln in out.splitlines() if ln.strip()][-1] if out.strip() else "sem saída"
    baselines.append(("Oráculos ST + espelhos (`4.1c`)", " ".join(st_cmd), rc, dt, st_summary[:110]))

    print("[4.2] Running ST BoardVm Rust contracts...", flush=True)
    st_vm_cmd = ["cargo", "+1.100.0", "test", "--offline", "--locked", "-p", "dendri-sync", "--test", "st_bank_contracts"]
    rc, out, err, dt = run_cmd(st_vm_cmd, timeout=300.0)
    vm_line = next((ln.strip() for ln in out.splitlines() if "test result:" in ln), f"exit {rc}")
    baselines.append(("Contratos `BoardVm` do banco ST", " ".join(st_vm_cmd), rc, dt, vm_line))

    print("[4.2] Running CodeStudio source-only test...", flush=True)
    cs_cmd = [
        "cargo", "+1.100.0", "test", "--offline", "--locked", "-p", "dendri-editor",
        "project_code_is_editable_translatable_and_saved_before_simulation",
    ]
    rc, out, err, dt = run_cmd(cs_cmd, timeout=300.0)
    cs_line = next((ln.strip() for ln in out.splitlines() if "test result:" in ln), f"exit {rc}")
    baselines.append(("CodeStudio `source-only`", " ".join(cs_cmd), rc, dt, cs_line))

    print("[4.2] Running modular `dendri import-dir` checks...", flush=True)
    import_results = run_modular_import_checks()

    print("[4.2] Running per-file Rust frontend & 4x4 audit (with hang isolation)...", flush=True)
    with tempfile.TemporaryDirectory(prefix="dendri-42-audit-") as tmpdir:
        tmp = Path(tmpdir)
        tsv_path = tmp / "audit.tsv"
        skip_path = tmp / "skip.txt"
        rows = run_audit_with_hang_recovery(tsv_path, skip_path)

    report = build_report(versions, baselines, import_results, rows)
    REPORT_PATH.write_text(report, encoding="utf-8")

    broken = verify_markdown_links(REPORT_PATH)
    if broken:
        raise SystemExit(f"Broken relative links in {REPORT_PATH}: {broken}")

    print(
        f"[4.2] Complete: {len(rows)} files audited -> {REPORT_PATH.relative_to(ROOT)} (zero broken links)",
        flush=True,
    )


if __name__ == "__main__":
    main()
