import assert from 'node:assert/strict';
import { mock, test } from 'node:test';
import {
  buildPrompt, callGeminiWithFallback, filterAndBudgetDiff, runReview, upsertPrComment,
} from './review.mjs';

const marker = '<!-- exile-gpui-ai-review -->';
const headSha = '1234567890abcdef1234567890abcdef12345678';
const logger = { log() {}, warn() {} };
const issueUrl = 'https://api.github.com/repos/example/Exile-GPUI/issues';
const env = {
  GEMINI_API_KEY: 'dummy-api-key',
  GITHUB_TOKEN: 'dummy-github-token',
  GITHUB_REPOSITORY: 'example/Exile-GPUI',
  PR_NUMBER: '42',
  BASE_SHA: 'a'.repeat(40),
  HEAD_SHA: headSha,
};

function patch(file, addition) {
  return `diff --git a/${file} b/${file}\n--- a/${file}\n+++ b/${file}\n@@ -1 +1 @@\n-old\n+${addition}\n`;
}

function geminiAnswer(text) {
  return Response.json({ candidates: [{ content: { parts: [{ thought: true, text: 'thought' }, { text }] } }] });
}

test('filters noise before reading patches and budgets crates first', () => {
  const first = 'crates/app/src/lib.rs';
  const second = 'crates/platform/src/lib.rs';
  const docs = 'docs/guide.md';
  const binary = 'crates/core/data.blob';
  const noise = [
    'Cargo.lock', 'tools/extract/package-lock.json', 'THIRD_PARTY_NOTICES.md', 'LICENSE-MIT',
    'asset.png', 'asset.jpg', 'asset.ico', 'asset.ttf', 'asset.woff2',
    'crates/core/tests/fixtures/maps.json', 'crates/fixtures/guide.json',
    'tools/extract/vendor/full.json', 'KakaoClient_poe2.txt',
  ];
  const firstPatch = patch(first, 'core app change');
  const secondPatch = patch(second, `platform change ${'y'.repeat(300)}`);
  const binaryPatch = `diff --git a/${binary} b/${binary}\nBinary files a/${binary} and b/${binary} differ\n`;
  const patches = { [first]: firstPatch, [second]: secondPatch, [binary]: binaryPatch };
  const readPatch = mock.fn((file) => patches[file]);
  const budget = firstPatch.length + 1 + secondPatch.indexOf('yyyy') + 8;

  const result = filterAndBudgetDiff([docs, binary, first, second, ...noise], readPatch, budget);

  assert.deepEqual(new Set(result.excluded), new Set([...noise, binary]));
  assert.deepEqual(result.truncated, [second, docs]);
  assert.deepEqual(readPatch.mock.calls.map(({ arguments: [file] }) => file), [binary, first, second]);
  assert.equal(result.diff.length, budget);
  assert.equal(result.diff, `${firstPatch}\n${secondPatch}`.slice(0, budget));
});

test('summarizes excluded and truncated files above the untrusted diff', () => {
  const prompt = buildPrompt({ diff: '+actual change', excluded: ['Cargo.lock'], truncated: ['src/long.rs'] });
  const text = prompt.contents[0].parts[0].text;
  const rules = prompt.system_instruction.parts[0].text;

  assert.ok(text.indexOf('Cargo.lock') < text.indexOf('+actual change'));
  assert.ok(text.indexOf('src/long.rs') < text.indexOf('+actual change'));
  assert.match(rules, /05c93905c57a70f4177a59281dd096ddcaf4a3fd/);
  for (const rule of ['App::activate', 'Window::activate_window', 'AttachThreadInput', 'SetForegroundWindow', '개인정보', 'Critical']) {
    assert.ok(rules.includes(rule));
  }
});

test('skips missing API keys before reading the diff or calling fetch', async () => {
  const fetchImpl = mock.fn();
  const readDiff = mock.fn();

  for (const unset of [{}, { GEMINI_API_KEY: '   ' }]) {
    assert.deepEqual(await runReview({ env: unset, readDiff, fetchImpl, logger }), {
      status: 'skipped', reason: 'missing-api-key',
    });
  }
  assert.equal(fetchImpl.mock.callCount(), 0);
  assert.equal(readDiff.mock.callCount(), 0);
});

test('skips an empty filtered diff before calling fetch', async () => {
  const fetchImpl = mock.fn();
  const readDiff = () => filterAndBudgetDiff(['Cargo.lock'], () => assert.fail('lockfile patch read'));

  assert.deepEqual(await runReview({ env, readDiff, fetchImpl, logger }), {
    status: 'skipped', reason: 'empty-diff',
  });
  assert.equal(fetchImpl.mock.callCount(), 0);
});

for (const status of [429, 404, 503]) {
  test(`falls back on HTTP ${status} and sends the Gemini key only in the header`, async () => {
    const replies = [new Response(null, { status }), geminiAnswer('코드 리뷰')];
    const fetchImpl = mock.fn(async () => replies.shift());
    const prompt = buildPrompt({ diff: 'patch', excluded: [], truncated: [] });

    const result = await callGeminiWithFallback({ apiKey: env.GEMINI_API_KEY, prompt, fetchImpl, logger });

    assert.deepEqual(result, { status: 'reviewed', model: 'gemini-3.8-flash', text: '코드 리뷰' });
    const calls = fetchImpl.mock.calls.map(({ arguments: args }) => args);
    assert.deepEqual(calls.map(([url]) => url), [
      'https://generativelanguage.googleapis.com/v1beta/models/gemini-4-hydrogen:generateContent',
      'https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash:generateContent',
    ]);
    for (const [, options] of calls) {
      assert.equal(options.method, 'POST');
      assert.equal(options.headers['x-goog-api-key'], env.GEMINI_API_KEY);
      assert.deepEqual(JSON.parse(options.body), prompt);
    }
  });
}

test('skips review when every default model returns 429', async () => {
  const fetchImpl = mock.fn(async () => new Response(null, { status: 429 }));
  const readDiff = () => ({ diff: 'patch', excluded: [], truncated: [] });

  assert.deepEqual(await runReview({ env, readDiff, fetchImpl, logger }), {
    status: 'skipped', reason: 'gemini-unavailable',
  });
  assert.deepEqual(fetchImpl.mock.calls.map(({ arguments: [url] }) => new URL(url).pathname), [
    '/v1beta/models/gemini-4-hydrogen:generateContent',
    '/v1beta/models/gemini-3.8-flash:generateContent',
    '/v1beta/models/gemini-3.5-flash-lite:generateContent',
  ]);
});

test('uses the configured model order and posts the completed review', async () => {
  const readDiff = () => ({ diff: 'patch', excluded: [], truncated: [] });
  const replies = [new Response(null, { status: 429 }), geminiAnswer('리뷰'), Response.json([]), Response.json({})];
  const fetchImpl = mock.fn(async () => replies.shift());

  assert.deepEqual(await runReview({
    env: { ...env, GEMINI_MODELS: ' custom-first, , custom-second ' }, readDiff, fetchImpl, logger,
  }), { status: 'reviewed', model: 'custom-second', method: 'POST' });
  const calls = fetchImpl.mock.calls.map(({ arguments: args }) => args);
  assert.match(calls[0][0], /\/custom-first:generateContent$/);
  assert.match(calls[1][0], /\/custom-second:generateContent$/);
  assert.equal(calls[2][1].method, 'GET');
  assert.equal(calls[3][1].method, 'POST');
  assert.match(JSON.parse(calls[3][1].body).body, /리뷰/);
});

for (const existing of [false, true]) {
  const method = existing ? 'PATCH' : 'POST';
  test(`uses ${method} to upsert the bot's sticky PR comment`, async () => {
    const replies = [Response.json(existing ? [
      { id: 3, user: { login: 'contributor' }, body: `${marker}\nspoof` },
    ] : [], existing ? {
      headers: { Link: `<${issueUrl}/42/comments?per_page=100&page=2>; rel="next"` },
    } : {})];
    if (existing) {
      replies.push(Response.json([{ id: 7, user: { login: 'github-actions[bot]' }, body: `${marker}\nold review` }]));
    }
    replies.push(Response.json({}, { status: existing ? 200 : 201 }));
    const fetchImpl = mock.fn(async () => replies.shift());
    const model = 'gemini-3.8-flash';

    assert.equal(await upsertPrComment({
      repository: env.GITHUB_REPOSITORY, prNumber: env.PR_NUMBER, token: env.GITHUB_TOKEN,
      model, headSha, text: '새 리뷰', fetchImpl,
    }), method);

    const calls = fetchImpl.mock.calls.map(({ arguments: args }) => args);
    const expected = [[`${issueUrl}/42/comments?per_page=100&page=1`, 'GET']];
    if (existing) expected.push([`${issueUrl}/42/comments?per_page=100&page=2`, 'GET']);
    expected.push([existing ? `${issueUrl}/comments/7` : `${issueUrl}/42/comments`, method]);
    assert.deepEqual(calls.map(([url, options]) => [url, options.method]), expected);
    const options = calls.at(-1)[1];
    assert.equal(options.headers.Authorization, `Bearer ${env.GITHUB_TOKEN}`);
    assert.equal(JSON.parse(options.body).body, `${marker}\n\n새 리뷰\n\n---\n모델 \`${model}\` · 리뷰 기준 커밋 \`1234567\``);
  });
}
