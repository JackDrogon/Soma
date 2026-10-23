"""Path policy for archived analysis tools; no measurement rules live here."""
import os
import subprocess
from pathlib import Path


def repo_root():
    return Path(subprocess.check_output(
        ['git', '-C', str(Path(__file__).resolve().parent), 'rev-parse', '--show-toplevel'],
        text=True, timeout=5,
    ).strip())


def output_path(requested, name):
    root = repo_root()
    base = Path(os.environ.get('PARSER_PERF_OUT', root / '_ref/tmp/parser-perf'))
    path = (base / name if str(requested) == '-' else Path(requested)).resolve()
    archive = Path(__file__).resolve().parent.parent
    if path.is_relative_to(archive):
        raise SystemExit(f'TRACE archive FAILED output is retained evidence: {path}')
    return path
