// Chromium regression for DOT-QA-001 and DOT-QA-002 with synthetic, isolated state.
import assert from 'node:assert/strict';
import {spawn, execFileSync} from 'node:child_process';
import {randomBytes} from 'node:crypto';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {setTimeout as delay} from 'node:timers/promises';

const [controller, output] = process.argv.slice(2).map(path => resolve(path));
const dir = mkdtempSync(join(resolve('var'), 'dashboard-entry-'));
const db = join(dir, 'controller.db');
const token = randomBytes(32).toString('hex');
const note = 'Review synthetic onboarding checklist';
let service, browser, socket;
async function until(check) {
  let problem;
  for (let i = 0; i < 100; i++) {
    try { const value = await check(); if (value) return value; }
    catch (error) { problem = error; }
    await delay(100);
  }
  throw Error('Timed out waiting for dashboard: ' + (problem?.message || 'condition not met'));
}
try {
  service = spawn(controller, ['--database', db, '--sandbox-root', join(dir,'artifacts'),
    '--serve','127.0.0.1:0'], {
    env: {...process.env, COGNITIVE_AUTH_TOKEN:token}, stdio:['ignore','pipe','inherit'],
  });
  const lines = createInterface({input:service.stdout});
  const boot = await Promise.race([(async () => {
    for await (const line of lines) {
      try { const json=JSON.parse(line); if(json.bind_addr) return json; } catch {}
    }
    throw Error('Controller exited before announcing its address');
  })(), delay(10000).then(() => { throw Error('Controller startup timed out'); })]);
  const base = 'http://' + boot.bind_addr;
  const profile = join(dir,'profile');
  browser = spawn('/snap/bin/chromium',['--headless=new','--disable-gpu','--disable-background-networking',
    '--disable-component-update','--disable-sync','--no-first-run','--no-proxy-server',
    '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
    '--remote-debugging-port=0','--user-data-dir='+profile,'about:blank'],{stdio:['ignore','ignore','inherit']});
  const [port, endpoint] = await until(() => readFileSync(join(profile,'DevToolsActivePort'),'utf8').trim().split('\n'));
  socket = new WebSocket('ws://127.0.0.1:'+port+endpoint);
  const pending = new Map();
  let seq = 0;
  await new Promise((ok,err) => { socket.onopen=ok; socket.onerror=err; });
  socket.onmessage = ({data}) => {
    const message = JSON.parse(data);
    pending.get(message.id)?.(message);
  };
  let session;
  const call = (method, params = {}) => new Promise((ok,err) => {
    const id = ++seq;
    const timer = setTimeout(() => {pending.delete(id); err(Error(method+' timed out'));}, 5000);
    pending.set(id, ({error,result}) => {
      clearTimeout(timer);
      pending.delete(id);
      error ? err(Error(error.message)) : ok(result);
    });
    socket.send(JSON.stringify({id,method,params,sessionId:session}));
  });
  const {targetId} = await call('Target.createTarget',{url:'about:blank'});
  ({sessionId:session} = await call('Target.attachToTarget',{targetId,flatten:true}));
  const js = async expression => {
    const {result, exceptionDetails} = await call('Runtime.evaluate',{expression,returnByValue:true});
    if(exceptionDetails) throw Error(result.description);
    return result.value;
  };
  const field = async (selector, value) => {
    const literal = JSON.stringify(selector);
    await until(() => js(`!!document.querySelector(${literal})`));
    await js(`document.querySelector(${literal}).focus()`);
    await call('Input.insertText',{text:value});
    for(const type of ['keyDown','keyUp'])
      await call('Input.dispatchKeyEvent',{type,key:'Enter',code:'Enter',windowsVirtualKeyCode:13,...(type==='keyDown' ? {text:'\r',unmodifiedText:'\r'} : {})});
  };
  const screenshot = async name => {
    const {data} = await call('Page.captureScreenshot',{format:'png'});
    writeFileSync(join(output,name+'.png'),Buffer.from(data,'base64'));
  };
  await call('Page.navigate',{url:base+'/dashboard'});
  await until(() => js("location.pathname==='/sign-in' && !!document.querySelector('#secret')"));
  await screenshot('sign-in');
  await field('#secret','synthetic wrong value');
  await until(() => js("document.body.innerText.includes('was rejected')"));
  await field('#secret',token);
  await until(() => js("location.pathname==='/dashboard/workspace' && !!document.querySelector('[name=content]')"));
  await call('Page.navigate',{url:base+'/dashboard?view=inbox'});
  await until(() => js("!!document.querySelector('[name=raw_text]')"));
  await js("document.querySelector('[name=raw_text]').focus()");
  await call('Input.insertText',{text:note});
  await js("document.querySelector('[name=raw_text]').form.requestSubmit()");
  await until(() => js(`document.body.innerText.includes(${JSON.stringify(note)})`));
  await call('Page.navigate',{url:base+'/dashboard/search'});
  await until(() => js("location.pathname==='/dashboard/search'"));
  await field('[name=q]','onboarding');
  const resultId = await until(() => js(`Array.from(document.querySelectorAll('tbody tr'))
    .find(row=>row.textContent.includes(${JSON.stringify(note)}))?.querySelector('code')?.textContent`));
  assert.equal(await js("document.querySelector('[name=scope]').value"),'personal,inbox.personal');
  await screenshot('inbox-search');
  await call('Page.navigate',{url:base+'/dashboard/search?q=onboarding&scope=unrelated'});
  await until(() => js("new URLSearchParams(location.search).get('scope')==='unrelated' && !!document.querySelector('tbody')"));
  assert.equal(await js(`document.body.innerText.includes(${JSON.stringify(note)})`),false);
  await js("document.querySelector('form[action=\"/sign-out\"] button').click()");
  await until(() => js("location.pathname==='/sign-in' && !!document.querySelector('#secret')"));
  await call('Page.navigate',{url:base+'/dashboard'});
  await until(() => js("location.pathname==='/sign-in' && !!document.querySelector('#secret')"));
  const stored = execFileSync('python3',['-c',`import json,sqlite3,sys
db=sqlite3.connect('file:'+sys.argv[1]+'?mode=ro',uri=True)
print(json.dumps(db.execute("SELECT scope,raw_text FROM inbox_items WHERE inbox_id=?", (sys.argv[2],)).fetchone()))`,db,resultId],{encoding:'utf8'});
  assert.deepEqual(JSON.parse(stored),['inbox.personal',note]);
  console.log(JSON.stringify({browser:(await call('Browser.getVersion')).product,
    checks:['bad secret denied','sign-in','capture','default search','unrelated scope excluded','sign-out','persisted SQLite row'],resultId}));
} finally {
  socket?.close();
  for(const child of [browser,service]) if(child && child.exitCode===null && child.signalCode===null) {
    const done = new Promise(ok => child.once('exit',ok));
    child.kill();
    await Promise.race([done,delay(3000)]);
  }
  rmSync(dir,{recursive:true,force:true,maxRetries:5,retryDelay:100});
}
