'use strict';
const el = id => document.getElementById(id);
let token = '', busy = false, view = {}, lastMessages = '', lastQuestions = '';
function message(tag, text) {
  const node = document.createElement(tag);
  node.textContent = text;
  return node;
}
function render(data) {
  view = data;
  el('login').hidden = true;
  el('editor').hidden = false;
  el('folder').textContent = (data.watchOnly ? '閲覧専用 ・ ' : '') + data.cwd;
  for (const id of ['send', 'text', 'stop']) el(id).hidden = !!data.watchOnly;
  el('state').textContent = data.pending?.length ? '確認待ち' : data.turn ? '実行中' : '接続済み';
  el('send').disabled = !!data.turn;
  el('stop').disabled = !data.turn;
  const items = JSON.stringify(data.messages || []);
  if (lastMessages !== items) {
    lastMessages = items;
    const nearBottom = document.documentElement.scrollHeight - window.scrollY < window.innerHeight + 120;
    el('history').replaceChildren(...(data.messages || []).flat().map(item => {
      const node = message('article', item.text);
      if (item.role === 'あなた') node.className = 'mine';
      return node;
    }));
    if (nearBottom) window.scrollTo(0, document.body.scrollHeight);
  }
  const pending = JSON.stringify(data.pending || []);
  if (lastQuestions === pending) return;
  lastQuestions = pending;
  el('requests').replaceChildren(...(data.pending || []).map(q => {
    if (q.pc) return message('aside', 'この確認にはPCでの回答が必要です。');
    const card = message('aside', 'コマンドの実行を許可しますか？');
    card.append(message('pre', JSON.stringify(q.params, null, 2)));
    for (const accept of [false, true]) {
      const b = message('button', accept ? '一度だけ許可' : '拒否');
      b.onclick = () => call('answer', {id:q.id, accept});
      card.append(b);
    }
    return card;
  }));
}
async function call(action, extra = {}) {
  if (busy || !token) return;
  busy = true;
  try {
    const res = await fetch('/action', {
      method: 'POST', headers: {'Content-Type':'application/json', Authorization: 'Bearer ' + token},
      body: JSON.stringify({action, serial:view.serial, ...extra}), signal:AbortSignal.timeout(15000)
    });
    if (res.status === 403) {
      token = ''; view = {}; lastMessages = lastQuestions = '';
      el('login').hidden = false; el('editor').hidden = true;
      for (const id of ['history', 'requests', 'folder']) el(id).replaceChildren();
    }
    if (!res.ok) throw Error('接続先、端末、接続キーを確認してください。');
    const data = await res.json();
    if (data.error) throw Error(data.error);
    if (action === 'send') el('text').value = '';
    el('err').textContent = '';
    render(data);
  } catch(e) {
    el('state').textContent = '要確認';
    el('err').textContent = e.message;
  } finally { busy = false; }
}
el('connect').onclick = () => {token = el('key').value.trim();el('key').value = '';call('status')};
el('send').onclick = () => {const text = el('text').value;if (text.trim()) call('send',{text})};
el('stop').onclick = () => call('stop',{turn:view.turn});
el('refresh').onclick = () => call('status');
setInterval(() => { if (!document.hidden && view.turn) call('status') }, 3000);
