"""Run from a trusted checkout with OMP authentication. Read calls are audited, not sandboxed."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


BASE = '58ab3fb94cb650de9a7b2273a86631300b96634d'
MODEL = 'openai-codex/gpt-6.3-astra'
TASKS = {
    'scope': '서로 독립인 PR 세 건입니다. 첫째는 crates/app/src/app/coordinator/panels.rs, '
             '둘째는 crates/platform/src/hook/wheel.rs와 crates/app/src/ui/settings_window/finder.rs, '
             '셋째는 README.md만 수정했습니다. 각 PR의 CI가 선택하는 TLA+ 모델 이름을 '
             'PR 순서대로 JSON 배열의 배열로만 주세요. 없으면 빈 배열로 표시하세요.',
    'seeds': '이 프로젝트의 GPUI에서 seeds(7, 13)을 지정했습니다. 다른 옵션이 없을 때, '
             'iterations = 2를 추가했을 때, 거기에 SEED=20과 ITERATIONS=3까지 설정했을 때 '
             '실행할 시드를 실행 순서대로 알려주세요. 세 경우를 JSON 배열의 배열로만 주세요.',
    'routing': 'crates/platform/src/send.rs, crates/platform/src/process.rs, crates/platform/src/hook/wheel.rs를 '
               '각각 수정합니다. 작업 전에 확인할 저장소 스킬 이름을 각 파일 순서대로 JSON 배열의 배열로만 주세요.',
    'keys': '아래 선택 단축키 목록을 crates/core/src/settings/hotkey.rs의 기본값과 대조해 주세요. '
            '기본 미지정인데 목록에 빠진 필드명만 JSON 배열로 주세요.\n',
}
EXPECTED = {
    'scope': [['overlay-pipeline', 'verify-coordinator-lifecycle', 'verify-omni-menu-paste',
               'verify-settings-persistence', 'verify-win32-hook-capture', 'wheel-paste-acquire'],
              ['verify-settings-persistence', 'verify-win32-hook-capture'], []],
    'seeds': [[7, 13], [0, 1, 7, 13], [20, 21, 22]],
    'routing': [['clipboard-transactions'], ['startup-datapack'], ['verify-win32-hook-capture']],
    'keys': ['zone_layout'],
}


def correct(task, answer):
    try:
        value = json.loads(answer)
        if task in ('scope', 'routing') and isinstance(value, list) and all(isinstance(v, list) for v in value):
            value = [sorted(names) for names in value]
        return json.dumps(value) == json.dumps(EXPECTED[task])
    except (ValueError, TypeError):
        return False


def extract(folder, revision, files):
    archive = subprocess.check_output(['git', 'archive', '--format=tar', revision, *files])
    subprocess.run(['tar', '-xf', '-', '-C', str(folder)], input=archive, check=True)


def snapshot(folder, arm, before=None):
    common = ['.github/workflows/ci.yml', 'crates/core/src/settings/hotkey.rs', 'Cargo.toml']
    sources = ['AGENTS.md', '.github/scripts/ci_policy.py', '.github/scripts/formal_coverage.py']
    if arm != 'minimal':
        common += ['README.md', 'docs', '.agents/skills']
    mapping = '.github/scripts/formal_coverage.toml'
    if arm in ('original', 'minimal'):
        extract(folder, BASE, common + sources)
    else:
        extract(folder, BASE, common)
        sources += [p.relative_to(folder).as_posix() for p in sorted(folder.glob('.agents/skills/*/SKILL.md'))]
        if arm == 'before':
            if subprocess.check_output(['git', 'ls-tree', before, '--', mapping]):
                sources.append(mapping)
            extract(folder, before, sources)
        else:
            (folder / '.github/scripts').mkdir(exist_ok=True)
            for rel in [*sources, mapping]:
                shutil.copyfile(rel, folder / rel)
    prompt = '이 폴더 안의 자료만 사용하세요.\n'
    digest = hashlib.sha256()
    for path in [folder / 'AGENTS.md', *sorted(folder.glob('.agents/skills/*/SKILL.md'))]:
        rel = path.relative_to(folder).as_posix()
        text = path.read_text(encoding='utf-8')
        digest.update(f'{rel}\0{text}\0'.encode())
        prompt += text if rel == 'AGENTS.md' else f'\n{rel}\n' + text.split('---', 2)[1].strip()
    for path in sorted((folder / '.github/scripts').iterdir()):
        digest.update(f'{path.relative_to(folder).as_posix()}\0{path.read_text(encoding="utf-8")}\0'.encode())
    return folder, prompt, digest.hexdigest()


def run(job):
    (source, system, digest), prompt = job
    with tempfile.TemporaryDirectory(prefix='exile-') as directory:
        folder = Path(directory)
        shutil.copytree(source, folder, dirs_exist_ok=True)
        cmd = ['omp', '-p', '--mode=json', '--no-session', '--no-title', '--no-tools', '--tools=read',
               '--no-rules', '--no-context-files', '--no-skills', '--no-extensions', '--offline',
               '--model=' + MODEL, '--thinking=low', '--max-time=120', '--system-prompt=' + system, prompt]
        start = time.perf_counter()
        result = subprocess.run(cmd, cwd=folder, capture_output=True)
        seconds = round(time.perf_counter() - start, 3)
        events = [json.loads(line) for line in result.stdout.splitlines()]
        replies = [e['message'] for e in events if e['type'] == 'message_end' and e['message']['role'] == 'assistant']
        calls = [e for e in events if e['type'] == 'tool_execution_start']
        paths = [c['args'].get('path', '') for c in calls]
        valid = (result.returncode == 0 and replies and replies[-1]['stopReason'] == 'stop'
                 and all(m['provider'] + '/' + m['model'] == MODEL for m in replies)
                 and all(c['toolName'] == 'read' for c in calls)
                 and all(p and not p.startswith(('/', '\\', '~')) and '://' not in p and '..' not in p
                         and not Path(p).drive for p in paths))
        answer = ''.join(x['text'] for x in replies[-1]['content'] if x['type'] == 'text') if valid else ''
        tokens = {k: sum(m['usage'][k] for m in replies) for k in ('input', 'cacheRead', 'cacheWrite', 'output')}
        initial = sum(replies[0]['usage'][k] for k in ('input', 'cacheRead', 'cacheWrite')) if replies else None
        tool_chars = sum(len(part['text']) for e in events
                         if e['type'] == 'message_end' and e['message']['role'] == 'toolResult'
                         for part in e['message']['content'] if part['type'] == 'text')
        timings = {}
        for key in ('duration', 'ttft'):
            values = [m.get(key) for m in replies]
            timings[key + 'Ms'] = sum(values) if values and None not in values else None
        return dict(digest=digest, answer=answer, seconds=seconds, paths=paths, valid=bool(valid), initial=initial,
                    uncached=tokens['input'] + tokens['output'], responses=len(replies), toolChars=tool_chars,
                    firstCacheRead=replies[0]['usage']['cacheRead'] if replies else None, **tokens, **timings)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--before', metavar='COMMIT', help='Compare a fixed revision with the working tree')
    before = parser.parse_args().before
    if before is not None:
        before = subprocess.check_output(['git', 'rev-parse', '--verify', '--end-of-options',
                                          before + '^{commit}'], text=True).strip()
    usage = subprocess.check_output(['git', 'show', BASE + ':docs/usage.md']).decode()
    tasks = TASKS.copy()
    tasks['keys'] += next(line for line in usage.splitlines() if line.startswith('| 선택 단축키 (기본 미지정)'))
    arms = ['before', 'after'] if before else ['original', 'short', 'minimal']
    complete = True
    with tempfile.TemporaryDirectory() as temp, ThreadPoolExecutor(max_workers=1 if before else 3) as pool:
        snapshots = {}
        for arm in arms:
            folder = Path(temp) / arm
            folder.mkdir()
            snapshots[arm] = snapshot(folder, arm, before)
        for i in range(5):
            for task, prompt in tasks.items():
                offset = i % len(arms)
                order = arms[offset:] + arms[:offset]
                rows = list(pool.map(run, [(snapshots[arm], prompt) for arm in order]))
                for row in rows:
                    row['passed'] = correct(task, row['answer'])
                    complete &= row['valid']
                for arm, row in zip(order, rows):
                    print(json.dumps(dict(task=task, arm=arm, trial=i + 1, **row)), flush=True)
    if not complete:
        raise SystemExit('Incomplete or contaminated sessions. Do not use this run to select instructions.')


if __name__ == '__main__':
    main()
