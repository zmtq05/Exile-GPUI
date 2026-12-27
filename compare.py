"""Run with Python 3.11+ and two pairs of binaries built with measure.patch."""
import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile


def sample(exe, args, env):
    run = subprocess.run([exe, *args, '--nocapture'], capture_output=True, encoding='utf-8',
                         timeout=60, env=env, check=True)
    if 'test result: ok. 1 passed; 0 failed;' not in run.stdout:
        raise ValueError(run.stdout)
    return dict(line.split(' ', 1) for line in run.stdout.splitlines()
                if line.startswith(('FINDER_US ', 'POB_BYTES ', 'POB_NS ')))


def compare(before, after):
    results = []
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, EXILE_GPUI_UI_SHOTS=tmp, EXILE_GPUI_HOME=tmp,
                   EXILE_GPUI_UI_SHOTS_ONLY='settings-finder')
        env.pop('RECORD_FRAMES', None)
        for trial in range(7):
            for side, (app, ui) in [('before', before), ('after', after)]:
                level = sample(app, ['level_up_names_the_pob_tree_and_skill_set_for_that_level'], env)
                finder = sample(ui, ['--ignored', 'capture_ui'], env)
                keys = json.loads(finder['FINDER_US'])
                if len(keys) != 20 or min(keys) <= 0 or int(level['POB_NS']) <= 0:
                    raise ValueError((keys, level))
                results.append(dict(trial=trial + 1, side=side, xml_bytes=int(level['POB_BYTES']),
                                    level_ns=int(level['POB_NS']), keys_us=keys,
                                    key_median_us=statistics.median(keys)))
    if len({row['xml_bytes'] for row in results}) != 1 or results[0]['xml_bytes'] < 200_000:
        raise ValueError('different or missing large inputs')
    for side in ['before', 'after']:
        for key in ['level_ns', 'key_median_us']:
            data = [row[key] for row in results if row['side'] == side]
            print(side, key, statistics.median(data), min(data), max(data))
    Path('samples.json').write_text(json.dumps(results, indent=2) + '\n', encoding='utf-8')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    for version in ['before', 'after']:
        parser.add_argument('--' + version, nargs=2, type=Path, required=True, metavar=('LIB', 'UI_SHOTS'))
    args = parser.parse_args()
    compare(args.before, args.after)
