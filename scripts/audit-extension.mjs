// Exercise the unpacked MV3 popup, service worker and private controller with synthetic ATS pages.
import {spawn, execFileSync, spawnSync} from 'node:child_process';
import {mkdtempSync, mkdirSync, readFileSync, writeFileSync, readdirSync, copyFileSync, rmSync} from 'node:fs';
import {resolve, join} from 'node:path';
import {createServer} from 'node:http';
import {randomBytes,createHash} from 'node:crypto';
import assert from 'node:assert/strict';
import {setTimeout as delay} from 'node:timers/promises';

const root = resolve(import.meta.dirname, '..');
const dir = mkdtempSync(join(root,'var/browser-audit-'));
const token = randomBytes(32).toString('hex');
const server = createServer((req,res) => {
  if (req.method !== 'GET' || !/^\/(greenhouse|lever|ashby)$/.test(req.url)) {
    res.writeHead(404).end(); return;
  }
  res.setHeader('Content-Type','text/html');
  res.end(readFileSync(join(root,'fixtures/ats',req.url.slice(1)+'_mock.html')));
});
const listen = async s => { await new Promise(r => s.listen(0,'127.0.0.1',r)); return s.address().port; };
const fixturePort = await listen(server);
const reservation = createServer();
const port = await listen(reservation);
await new Promise(r => reservation.close(r));
const url = 'http://127.0.0.1:'+port;
const cliArgs = ['--database',join(dir,'db'),'--sandbox-root',join(dir,'artifacts')];
const cli = (...args) => JSON.parse(execFileSync(join(root,'target/release/cogctl'),[...cliArgs,...args]));
const until = async fn => {
  let last;
  for(let n=0;n<100;n++){ try {const v=await fn(); if(v)return v;} catch(e){last=e;} await delay(100); }
  throw Error('timed out waiting for browser/controller: '+(last?.message||'condition'));
};
let ctl, chrome, socket;
try {
  cli('career-profile-import','--file',join(root,'fixtures/ats/candidate_profile.synthetic.json'));
  ctl = spawn(join(root,'target/release/cognitive-controller'),[...cliArgs,'--serve','127.0.0.1:'+port],
    {env:{...process.env,COGNITIVE_AUTH_TOKEN:token},stdio:'ignore'});
  await until(async()=>(await fetch(url+'/v1/health',{headers:{Authorization:'Bearer '+token}})).ok);
  const profile = join(dir,'profile');
  mkdirSync(profile);
  chrome = spawn('/snap/bin/chromium',['--headless=new','--disable-gpu','--disable-background-networking',
    '--disable-component-update','--no-first-run','--no-default-browser-check','--disable-sync',
    '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1','--no-proxy-server','--user-data-dir='+profile,
    '--remote-debugging-port=0','--disable-extensions-except='+join(root,'extension'),
    '--load-extension='+join(root,'extension'),'about:blank'],{stdio:['ignore','ignore','inherit']});
  const endpoint=await until(()=>readFileSync(join(profile,'DevToolsActivePort'),'utf8').trim().split('\n'));
  socket=new WebSocket('ws://127.0.0.1:'+endpoint[0]+endpoint[1]);
  await new Promise((ok,err)=>{socket.onopen=ok;socket.onerror=err;});
  const calls=new Map(); let seq=0;
  socket.onmessage=({data})=>{ const obj=JSON.parse(data);calls.get(obj.id)?.(obj); };
  function call(method,params={},sessionId){
    return new Promise((ok,err)=>{
      const id=++seq;
      const timer=setTimeout(()=>{calls.delete(id);err(Error(method+' timed out'));},10000);
      calls.set(id,obj=>{clearTimeout(timer);calls.delete(id);obj.error?err(Error(obj.error.message)):ok(obj.result);});
      socket.send(JSON.stringify({id,method,params,sessionId}));
    });
  }
  const attach=async targetId=>(await call('Target.attachToTarget',{targetId,flatten:true})).sessionId;
  const evaluate=async(session,expression)=>{
    const {result,exceptionDetails}=await call('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true},session);
    if(exceptionDetails)throw Error(result.description||exceptionDetails.text);
    return result.value;
  };
  // Chromium derives an unpacked extension's ID from its absolute path.
  const id=createHash('sha256').update(join(root,'extension')).digest('hex').slice(0,32)
    .replace(/[0-9a-f]/g,c=>String.fromCharCode(97+parseInt(c,16)));
  const popupUrl='chrome-extension://'+id+'/popup.html';
  const popup=await call('Target.createTarget',{url:popupUrl});
  const session=await attach(popup.targetId);
  const ui=expr=>evaluate(session,expr);
  await until(()=>ui("document.readyState==='complete' && !!document.querySelector('#btn-save-cfg')"));
  await ui(`document.querySelector('#controller-url').value=${JSON.stringify(url)};document.querySelector('#bearer-token').value=${JSON.stringify(token)};document.querySelector('#btn-save-cfg').click()`);
  await until(()=>ui("document.querySelector('#profile-select').value"));
  const results=[];
  for(const platform of ['greenhouse','lever','ashby']){
    const page=await call('Target.createTarget',{url:'http://127.0.0.1:'+fixturePort+'/'+platform});
    await call('Target.activateTarget',{targetId:page.targetId});
    const ats=await attach(page.targetId);
    await until(()=>evaluate(ats,"!!document.querySelector('form')"));
    const click=async(id,regex)=>{
      await ui(`document.querySelector('#status').textContent=''; document.querySelector('#${id}').click()`);
      const status=await until(()=>ui("document.querySelector('#status').textContent"));
      assert.match(status,regex);return status;
    };
    await click('btn-extract',/Extracted/);
    await click('btn-inbox',/Saved to Inbox: (?!undefined).+/);
    const prepared=await click('btn-prepare',/Prepared snapshot .*Draft /);
    const draftId=prepared.match(/Draft ([^:]+):/)[1];
    const {draft}=cli('career-mock','inspect',draftId);
    assert.equal(draft.state,'needs_answers');
    const observed={platform,draft:draftId,state:draft.state,issues:draft.steps.flatMap(s=>Object.keys(s.issues))};
    if(platform==='ashby'){
      assert(observed.issues.includes('captcha_present_owner_must_complete_manually'));
    } else {
      const answers=platform==='lever'?{sponsorship_needed:'no'}:{
        first_name:'Synthetic',last_name:'Candidate',location_city:'Remote',
        work_auth_us:'yes',privacy_consent:'yes'
      };
      const path=join(dir,'answers.json');
      writeFileSync(path,JSON.stringify(answers));
      const revised=cli('career-mock','revise',draftId,String(draft.version),path);
      assert.equal(revised.draft.state,'ready_for_approval');
      const dash=await call('Target.createTarget',{url:'about:blank'});
      const d=await attach(dash.targetId);
      await call('Network.enable',{},d);
      await call('Network.setExtraHTTPHeaders',{headers:{Authorization:'Bearer '+token}},d);
      await call('Page.navigate',{url:url+'/dashboard'},d);
      for(const action of ['approve','submit']){
        const button=await until(()=>evaluate(d,`!!document.querySelector('#mock-row-${draftId} input[value="${action}"]')`));
        assert(button);
        await evaluate(d,`document.querySelector('#mock-row-${draftId} input[value="${action}"]').form.requestSubmit()`);
      }
      const confirmed=await until(()=>{const result=cli('career-mock','inspect',draftId);return result.receipt&&result;});
      assert.equal(confirmed.draft.state,'submitted_confirmed');
      observed.state=confirmed.draft.state;
      observed.receipt=confirmed.receipt.reference;
      await call('Target.closeTarget',{targetId:dash.targetId});
    }
    results.push(observed);
    await call('Target.closeTarget',{targetId:page.targetId});
  }
  const backups=join(dir,'backups');
  execFileSync('sh',[join(root,'scripts/backup-and-verify.sh'),'--source',cliArgs[1],'--backup-dir',backups]);
  const restored=join(dir,'restore');mkdirSync(restored);
  const copy=join(restored,'controller.db');
  copyFileSync(join(backups,readdirSync(backups).find(f=>f.endsWith('.db'))),copy);
  for(const row of results.filter(r=>r.receipt)){
    const op=['--database',copy,'--sandbox-root',join(restored,'artifacts'),'career-mock'];
    const inspect=()=>JSON.parse(execFileSync(join(root,'target/release/cogctl'),[...op,'inspect',row.draft]));
    const before=inspect();
    const denied=spawnSync(join(root,'target/release/cogctl'),[...op,'submit',row.draft,String(before.draft.version)],{encoding:'utf8'});
    assert.equal(denied.status,1);
    assert.match(denied.stderr,/unused approval/);
    assert.deepEqual(inspect(),before);
    row.restored_replay='denied; original receipt retained';
  }
  console.log(JSON.stringify({browser:(await call('Browser.getVersion')).product,extension_capture_and_prepare:results},null,2));
  await call('Browser.close').catch(()=>{});
} finally {
  socket?.close();
  for(const child of [chrome,ctl]) if(child?.pid && child.exitCode===null && child.signalCode===null){
    const exited=new Promise(r=>child.once('exit',r));child.kill();await Promise.race([exited,delay(3000)]);
  }
  server.close();rmSync(dir,{recursive:true,force:true,maxRetries:5,retryDelay:200});
}
