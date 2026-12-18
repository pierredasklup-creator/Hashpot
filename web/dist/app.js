{
const $=id=>document.getElementById(id);
const RM=matchMedia('(prefers-reduced-motion: reduce)').matches;
const fmt=n=>n.toLocaleString('en-US');
const sol=n=>(n>=100?fmt(Math.round(n)):n.toFixed(2))+' SOL';
const esc=s=>String(s).replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const sleep=ms=>new Promise(r=>setTimeout(r,RM?0:ms));

/* ---------- SHA-256 (sync, tiny) ---------- */
const K=new Uint32Array([0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2]);
function sha256(msg){
  const l=msg.length,nb=((l+9+63)>>6)<<6,m=new Uint8Array(nb);m.set(msg);m[l]=0x80;
  const dv=new DataView(m.buffer);dv.setUint32(nb-4,l*8);
  const H=new Uint32Array([0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19]),W=new Uint32Array(64);
  const r=(x,n)=>(x>>>n)|(x<<(32-n));
  for(let o=0;o<nb;o+=64){
    for(let i=0;i<16;i++)W[i]=dv.getUint32(o+i*4);
    for(let i=16;i<64;i++){const a=W[i-15],b=W[i-2];W[i]=(W[i-16]+(r(a,7)^r(a,18)^(a>>>3))+W[i-7]+(r(b,17)^r(b,19)^(b>>>10)))>>>0}
    let [a,b,c,d,e,f,g,h]=H;
    for(let i=0;i<64;i++){const t1=(h+(r(e,6)^r(e,11)^r(e,25))+((e&f)^(~e&g))+K[i]+W[i])>>>0,t2=((r(a,2)^r(a,13)^r(a,22))+((a&b)^(a&c)^(b&c)))>>>0;h=g;g=f;f=e;e=(d+t1)>>>0;d=c;c=b;b=a;a=(t1+t2)>>>0}
    H[0]+=a;H[1]+=b;H[2]+=c;H[3]+=d;H[4]+=e;H[5]+=f;H[6]+=g;H[7]+=h;
  }
  const out=new Uint8Array(32),ov=new DataView(out.buffer);H.forEach((v,i)=>ov.setUint32(i*4,v));return out;
}
const toHex=b=>Array.from(b,x=>x.toString(16).padStart(2,'0')).join('');
const fromHex=h=>new Uint8Array(h.match(/../g).map(x=>parseInt(x,16)));
const rev=b=>Uint8Array.from(b).reverse();

/* ---------- toast ---------- */
let tT;function toast(m){const t=$('toast');t.textContent=m;t.classList.add('on');clearTimeout(tT);tT=setTimeout(()=>t.classList.remove('on'),3200)}

/* ---------- demo state ---------- */
const PRICE=0.01,CAP=390,LEAD=6,CLOSE=3,CONF=6,BLOCK_MS=30000;
const names=['satoshi_fan.sol','7xQp…f3Kd','moonmath.sol','Bq2T…9wLa','frostbyte.sol','H4ck…7nPz','orangepill.sol','3vRm…Aa1c','gm_miner.sol','Ck8u…Lq2e','dice.sol','9sYt…Wb4r'];
const pick=a=>a[Math.floor(Math.random()*a.length)];
function sampleHash(){let s='0000000000000000000';const z=s.length;s+='123456789abcdef'[Math.floor(Math.random()*15)];while(s.length<64)s+='0123456789abcdef'[Math.floor(Math.random()*16)];return s}
const S={tip:975412,round:null,wallet:null,history:[],relayers:[]};
function newRound(){
  const H=S.tip+LEAD;
  const seed=+(2+Math.random()*3).toFixed(2);
  S.round={H,entries:[],tickets:0,seed,pot:seed,status:'open',winner:null};
  // other players already in
  const n=4+Math.floor(Math.random()*5);for(let i=0;i<n;i++)addEntry(pick(names),20+Math.floor(Math.random()*600),false);
  renderRound();
}
function addEntry(who,count,mine){
  const r=S.round;const room=Math.floor((CAP-r.pot)/PRICE+1e-6);count=Math.min(count,room);if(count<=0)return 0;
  r.entries.push({who,first:r.tickets,count,mine});r.tickets+=count;r.pot=+(r.pot+count*PRICE).toFixed(2);return count;
}
function stage(){const r=S.round;if(r.status!=='open')return r.status;if(S.tip>=r.H-CLOSE)return 'closed';return 'open'}

/* history + relayers seed */
(function seed(){
  let h=975411;
  for(let i=0;i<7;i++){const n=2000+Math.floor(Math.random()*9000),hash=sampleHash(),w=Number(BigInt('0x'+hash)%BigInt(n));S.history.push({H:h-i*7,hash,tickets:n,w,pot:+(n*PRICE*1.03).toFixed(2),who:pick(names)})}
  const rel=[['frostbyte.sol','Fr0s…Byt3'],['relay-bot-01','Rly1…0x9a'],['orangepill.sol','0rng…P1ll'],['blockwatcher','Bw7c…k2Qe'],['gm_miner.sol','Gm9n…3rTs']];
  let base=4200;S.relayers=rel.map(([n,a],i)=>{const c=Math.round(base/(1+i*.7));return{n,a,c,tip:+(c*0.0005).toFixed(2)}});
})();

/* ---------- render ---------- */
function renderRound(){
  const r=S.round,st=stage();
  $('rH').textContent=fmt(r.H);$('rH2').textContent=fmt(r.H);
  const from=r.H-LEAD-1,to=r.H+CONF-1,n=to-from+1;
  const tr=$('track');tr.style.setProperty('--n',n);
  let html='';
  for(let h=from;h<=to;h++){
    const cls=['pip'];if(h<=S.tip)cls.push('mined');if(h===r.H)cls.push('target');if(h===r.H-CLOSE)cls.push('close');
    const tag=h===r.H?'DRAW':h===r.H-CLOSE?'CLOSE':h===to?'PAY':'';
    html+=`<div class="${cls.join(' ')}" title="Block ${fmt(h)}">${tag?`<span class="tag">${tag}</span>`:''}${String(h).slice(-2)}</div>`;
  }
  tr.innerHTML=html;
  const s=$('rStatus');s.className='status';
  let cd;
  if(st==='open'){s.textContent='Tickets on sale';cd=`Sales close in ${r.H-CLOSE-S.tip} block${r.H-CLOSE-S.tip===1?'':'s'}`}
  else if(st==='closed'){s.classList.add('closed');s.textContent=S.tip<r.H?'Sales closed · waiting for the block':'Block found · waiting for 6 confirmations';cd=S.tip<r.H?`Deciding block in ${r.H-S.tip}`:`${to-S.tip} more to go`}
  else {s.classList.add('draw');s.textContent='Drawn';cd='Next round opening'}
  $('rCountdown').textContent=cd;
  $('rPot').textContent=sol(r.pot);$('rTickets').textContent=fmt(r.tickets);
  const mine=r.entries.filter(e=>e.mine).reduce((a,e)=>a+e.count,0);$('rMine').textContent=fmt(mine);
  $('capFill').style.width=Math.min(100,r.pot/CAP*100)+'%';$('capTxt').textContent=CAP+' SOL';
  $('hsTip').textContent=fmt(S.tip);$('hsPot').textContent=sol(r.pot);$('hsNext').textContent=Math.max(0,r.H-S.tip);
  const odds=mine?`Your odds: ${(mine/r.tickets*100).toFixed(2)}%, about 1 in ${fmt(Math.max(1,Math.round(r.tickets/mine)))}.`:'Your odds update as other people buy.';
  $('odds').textContent=odds;
  const ul=$('myList'),mineE=r.entries.filter(e=>e.mine);
  ul.innerHTML=mineE.length?mineE.map(e=>`<li><span>#${fmt(e.first)}–#${fmt(e.first+e.count-1)}</span><span>${e.count} ticket${e.count>1?'s':''}</span></li>`).join(''):'<li style="color:var(--mute);font-family:var(--sans)">No tickets yet.</li>';
  $('bal').textContent=S.wallet?S.wallet.bal.toFixed(2)+' SOL':'—';
  updateBuy();
}
function updateBuy(){
  const q=Math.max(1,Math.min(5000,parseInt($('qty').value)||1));
  $('cost').textContent=(q*PRICE).toFixed(2)+' SOL';
  const b=$('buyBtn'),st=stage();
  if(!S.wallet){b.textContent='Connect wallet to play';b.disabled=false}
  else if(st!=='open'){b.textContent='Sales closed for this round';b.disabled=true}
  else if(S.round.pot+PRICE>CAP+1e-9){b.textContent='Sold out · next round soon';b.disabled=true}
  else {b.textContent=`Buy ${fmt(q)} ticket${q>1?'s':''}`;b.disabled=false}
}
function renderHistory(){
  $('histBody').innerHTML=S.history.slice(0,8).map(d=>`<tr><td class="mono">${fmt(d.H)}</td><td class="mono" title="${d.hash}">${d.hash.slice(0,6)}…${d.hash.slice(-8)}</td><td>${fmt(d.tickets)}</td><td class="mono">#${fmt(d.w)}</td><td>${sol(d.pot)}</td><td>${d.you?'<span class="you">You</span>':esc(d.who)}</td></tr>`).join('');
}
function renderLB(){
  const max=S.relayers[0].c;
  $('lb').innerHTML=S.relayers.map((r,i)=>`<div class="lb-row"><span class="rk">${i+1}</span><div class="nm">${esc(r.n)}<small>${esc(r.a)} · ${fmt(r.c)} headers</small><div class="hb" style="width:${(r.c/max*100).toFixed(0)}%"></div></div><span class="tip">${r.tip.toFixed(2)} SOL<br><span style="color:var(--mute)">tips</span></span></div>`).join('');
}

/* ---------- wallet + buy ---------- */
$('walletBtn').onclick=()=>{
  if(S.wallet){S.wallet=null;$('walletBtn').textContent='Connect wallet';toast('Demo wallet disconnected');}
  else{S.wallet={addr:'DeMo…'+Math.random().toString(36).slice(2,6),bal:5};$('walletBtn').textContent=S.wallet.addr+' · demo';toast('Demo wallet connected with 5 pretend SOL')}
  renderRound();
};
$('buyBtn').onclick=()=>{
  if(!S.wallet){$('walletBtn').click();return}
  const q=Math.max(1,Math.min(5000,parseInt($('qty').value)||1)),cost=q*PRICE;
  if(stage()!=='open')return;
  if(cost>S.wallet.bal+1e-9){toast('Not enough pretend SOL in the demo wallet');return}
  const got=addEntry('You',q,true);
  if(!got){toast('Round is sold out at the safety cap');return}
  S.wallet.bal-=got*PRICE;renderRound();
  toast(got<q?`Bought ${got}: the round hit its safety cap`:`Bought ${fmt(got)} ticket${got>1?'s':''} for ${(got*PRICE).toFixed(2)} SOL (demo)`);
};
$('qty').oninput=updateBuy;
$('qMinus').onclick=()=>{$('qty').value=Math.max(1,(parseInt($('qty').value)||1)-1);updateBuy()};
$('qPlus').onclick=()=>{$('qty').value=Math.min(5000,(parseInt($('qty').value)||1)+1);updateBuy()};
document.querySelectorAll('.presets button').forEach(b=>b.onclick=()=>{$('qty').value=b.dataset.q;updateBuy()});

/* ---------- block clock ---------- */
let blockTimer,busy=false;
function scheduleBlock(){clearTimeout(blockTimer);blockTimer=setTimeout(mineBlock,BLOCK_MS)}
async function mineBlock(){
  if(busy)return;busy=true;
  S.tip++;const hash=sampleHash();
  const rl=pick(S.relayers);rl.c++;rl.tip=+(rl.tip+0.0005).toFixed(4);S.relayers.sort((a,b)=>b.c-a.c);renderLB();
  const r=S.round;
  if(r.status==='open'&&S.tip===r.H)r.hash=hash;
  renderRound();
  await heroBlock(S.tip,hash,null);
  if(r.status==='open'&&S.tip>=r.H+CONF-1){
    const w=Number(BigInt('0x'+r.hash)%BigInt(r.tickets));
    const e=r.entries.find(e=>w>=e.first&&w<e.first+e.count);
    const payout=+(r.pot*0.9).toFixed(2);
    r.status='drawn';renderRound();
    await heroBlock(r.H,r.hash,{n:r.tickets,w,who:e.mine?'You':e.who,payout});
    S.history.unshift({H:r.H,hash:r.hash,tickets:r.tickets,w,pot:r.pot,who:e.who,you:e.mine});renderHistory();
    if(e.mine){S.wallet&&(S.wallet.bal+=payout);toast(`You won ${payout} pretend SOL!`)}else toast(`Block ${fmt(r.H)} picked ticket #${fmt(w)}. Winner: ${e.who}`);
    newRound();
  }
  busy=false;scheduleBlock();
}
$('mineBtn').onclick=()=>{if(!busy)mineBlock()};
// other players keep buying
setInterval(()=>{if(stage()==='open'&&Math.random()<.6){addEntry(pick(names),1+Math.floor(Math.random()*120),false);renderRound()}},4000);

/* ---------- hero machine ---------- */
const reels=$('reels');reels.innerHTML=Array.from({length:64},()=>'<div class="reel">0</div>').join('');
const cells=[...reels.children];
let gl=null;
async function heroBlock(height,hash,draw){
  $('mouthLabel').textContent=draw?`Drawing round ${fmt(height)}`:`Block ${fmt(height)} relayed`;
  $('cssBlockH').textContent=fmt(height);
  $('scrH').textContent=fmt(height);
  $('scrState').textContent=draw?'the deciding block':'double SHA-256';
  if(!draw){$('ticket').classList.add('off');$('modN').textContent='—';$('modW').textContent='—';$('tkNum').textContent='#—';$('tkT1').textContent='Next draw at block '+fmt(S.round.H);$('tkT2').textContent=`${Math.max(0,S.round.H+CONF-1-S.tip)} blocks to go · ${fmt(S.round.tickets)} tickets in`}
  await dropBlock();
  await spinTo(hash);
  if(draw){
    $('modN').textContent=fmt(draw.n);await sleep(500);
    $('modW').textContent='#'+fmt(draw.w);await sleep(400);
    $('tkNum').textContent='#'+fmt(draw.w);$('tkT1').textContent=draw.who==='You'?'You won!':'Winner drawn by Bitcoin';
    $('tkT2').textContent=`${draw.who} · paid ${draw.payout} SOL on Solana`;
    $('ticket').classList.remove('off');
  }
}
function dropBlock(){
  if(RM)return Promise.resolve();
  if(gl)return gl.drop();
  const b=$('cssBlock');
  return new Promise(res=>{const a=b.animate([{transform:'translateY(-120px) rotate(-20deg)',opacity:0},{transform:'translateY(40px) rotate(8deg)',opacity:1,offset:.6},{transform:'translateY(150px) rotate(0) scale(.4)',opacity:0}],{duration:1400,easing:'cubic-bezier(.3,.6,.4,1)'});a.onfinish=res;a.oncancel=res});
}
function spinTo(hash){
  const hx='0123456789abcdef';
  if(RM){cells.forEach((c,i)=>{c.textContent=hash[i];c.className='reel lock'+(hash[i]==='0'?' zero':'')});return Promise.resolve()}
  cells.forEach(c=>c.className='reel spin');
  return new Promise(res=>{
    const t0=performance.now(),dur=1600,per=22;
    function f(t){
      const el=t-t0;let done=true;
      cells.forEach((c,i)=>{
        const stop=dur*.35+i*per;
        if(el<stop){c.textContent=hx[(Math.random()*16)|0];done=false}
        else if(!c.classList.contains('lock')){c.textContent=hash[i];c.className='reel lock'+(hash[i]==='0'?' zero':'')}
      });
      done?res():requestAnimationFrame(f);
    }
    requestAnimationFrame(f);
  });
}

/* three.js scene: a glowing block falls into the machine, a chain drifts behind */
function initGL(){
  try{
    if(!window.THREE)return null;
    const cv=$('heroGL');
    const probe=document.createElement('canvas');
    if(!(probe.getContext('webgl')||probe.getContext('experimental-webgl')))return null;
    const T=THREE,ren=new T.WebGLRenderer({canvas:cv,antialias:true,alpha:true});
    ren.setPixelRatio(Math.min(2,devicePixelRatio||1));
    const scene=new T.Scene(),cam=new T.PerspectiveCamera(40,1,.1,100);cam.position.set(0,1,6.2);cam.lookAt(0,.5,0);
    scene.add(new T.AmbientLight(0x554466,.9));
    const key=new T.DirectionalLight(0xffd59a,1.3);key.position.set(3,5,4);scene.add(key);
    const rim=new T.PointLight(0x8fd0ff,1.2,20);rim.position.set(-4,2,-2);scene.add(rim);
    // face texture
    const tc=document.createElement('canvas');tc.width=tc.height=256;const x=tc.getContext('2d');
    const gr=x.createLinearGradient(0,0,256,256);gr.addColorStop(0,'#ffcf5c');gr.addColorStop(.6,'#f7931a');gr.addColorStop(1,'#a85800');x.fillStyle=gr;x.fillRect(0,0,256,256);
    x.strokeStyle='rgba(255,255,255,.55)';x.lineWidth=6;x.strokeRect(10,10,236,236);
    x.fillStyle='rgba(40,20,0,.55)';x.font='bold 17px monospace';for(let r=0;r<8;r++)x.fillText(sampleHash().slice(r*8%56,r*8%56+16),24,52+r*24);
    x.fillStyle='#2a1500';x.font='900 46px sans-serif';x.fillText('₿',100,150);
    const tex=new T.CanvasTexture(tc);
    const block=new T.Mesh(new T.BoxGeometry(1.8,1.8,1.8),new T.MeshStandardMaterial({map:tex,metalness:.35,roughness:.35,emissive:0x3a1a00}));
    scene.add(block);
    const edges=new T.LineSegments(new T.EdgesGeometry(block.geometry),new T.LineBasicMaterial({color:0xffe08a}));block.add(edges);
    // drifting chain
    const chain=new T.Group();
    for(let i=0;i<9;i++){const m=new T.Mesh(new T.BoxGeometry(.7,.7,.7),new T.MeshStandardMaterial({color:0x2a2333,metalness:.4,roughness:.6,emissive:0x0b0a10}));m.position.set(-8+i*2,2.4,-5);m.add(new T.LineSegments(new T.EdgesGeometry(m.geometry),new T.LineBasicMaterial({color:0x8fd0ff,transparent:true,opacity:.35})));chain.add(m)}
    scene.add(chain);
    const pg=new T.BufferGeometry(),pn=260,pp=new Float32Array(pn*3);for(let i=0;i<pn;i++){pp[i*3]=(Math.random()-.5)*20;pp[i*3+1]=(Math.random()-.2)*8;pp[i*3+2]=-Math.random()*10}
    pg.setAttribute('position',new T.BufferAttribute(pp,3));
    const pts=new T.Points(pg,new T.PointsMaterial({color:0x8fd0ff,size:.05,transparent:true,opacity:.6}));scene.add(pts);
    let fall=null,vis=true;
    const io=new IntersectionObserver(([e])=>{vis=e.isIntersecting});io.observe(cv);
    function size(){const w=cv.clientWidth,h=cv.clientHeight;if(!w||!h)return;ren.setSize(w,h,false);cam.aspect=w/h;cam.updateProjectionMatrix()}
    const ro=new ResizeObserver(size);ro.observe(cv);size();
    block.position.y=5;
    function frame(t){
      requestAnimationFrame(frame);if(!vis)return;
      chain.position.x=((t*.0004)%2);
      pts.rotation.y=t*.00003;
      if(fall){const p=Math.min(1,(t-fall.t0)/fall.d);
        if(p<.55){const q=p/.55;block.position.y=4.5-4.5*(q*q);block.scale.setScalar(1)}
        else if(p<.75){const q=(p-.55)/.2;block.position.y=Math.sin(q*Math.PI)*.35}
        else{const q=(p-.75)/.25;block.position.y=-q*2.4;block.scale.setScalar(1-q*.7)}
        block.rotation.x+=.02;block.rotation.y+=.035;
        if(p>=1){const r=fall.res;fall=null;block.position.y=5;r()}
      }else{block.rotation.y+=.01}
      ren.render(scene,cam);
    }
    requestAnimationFrame(frame);
    return{drop:()=>new Promise(res=>{fall={t0:performance.now(),d:1500,res}})};
  }catch(e){return null}
}
gl=RM?null:initGL();
if(!gl)document.documentElement.classList.add('no-gl');

/* ---------- verifier (REAL headers) ---------- */
const REAL=[
  {h:878976,x:'0080cb2a84fa5fcdb3c448a0dc7f38c6a7e55f1261fcec2f0b6d00000000000000000000a2282f81592e007e389fa35ed4a9f5559c2ebf12fa76b54f0316668dcba6d961af1f8467618c02178c74d981',note:'January 2025'},
  {h:870912,x:'00400120cf64d36a1cc69a0c28353dd122b987da0cce1a66f326000000000000000000005889e289fd6d4ad636c6a1cd8138c6b6e6f4475e706b01455545559c83cf172ea4a63b6770c00217063bb1cd',note:'November 2024'},
  {h:481829,x:'02000020230f7191cfa5c630dc171288b37336cb22d561b41e33bc0000000000000000008dc5b66144b35ae39736bd6e4c449ea3a1ea810b0bcdd87eafc7cae27b696ff05d489e59e93c01180333639c',note:'August 2017'},
  {h:32256,x:'010000004b0360d834a330ec7833e30e1f523ee05a0793361e29a73421964f980000000027b64a020af294e903feed93768705336a20090612a043f47af462a2f5e5b564f8ee3a4b6ad8001dd3a43707',note:'first difficulty jump, 2009'},
  {h:0,x:'0100000000000000000000000000000000000000000000000000000000000000000000003ba3edfd7a7b12b27ac72c3e67768f617fc81bc3888a51323a9fb8aa4b1e5e4a29ab5f49ffff001d1dac2b7c',note:'the genesis block'}
];
$('vBlock').innerHTML=REAL.map((b,i)=>`<option value="${i}">Block ${fmt(b.h)} · ${b.note}</option>`).join('');
const le32=(b,o)=>b[o]|(b[o+1]<<8)|(b[o+2]<<16)|(b[o+3]<<24)>>>0;
function targetHex(bits){const e=bits>>>24,m=bits&0x7fffff;let t=BigInt(m)*(1n<<BigInt(8*(e-3)));return t.toString(16).padStart(64,'0')}
function sampleEntries(n,w){
  // sample ticket ranges around the winning ticket for illustration
  const owners=['7xQp…f3Kd','moonmath.sol','Bq2T…9wLa','frostbyte.sol','H4ck…7nPz'];
  const size=Math.max(1,Math.round(n/37));const start=Math.max(0,Math.min(n-size,w-Math.floor(size*.4)));
  return {start,end:start+size-1,who:owners[w%owners.length]};
}
let vRun=0;
async function runVerify(){
  const id=++vRun,b=REAL[$('vBlock').value],raw=fromHex(b.x);
  let n=parseInt($('vN').value);if(!(n>=1))n=1;n=Math.min(n,1e8);$('vN').value=n;
  document.querySelectorAll('.vs').forEach(s=>s.classList.remove('on','ok'));
  const step=async(i,fn)=>{if(id!==vRun)throw 0;const el=$('vs'+i);el.classList.add('on');fn();await sleep(650);el.classList.add('ok')};
  try{
    await step(1,()=>{
      const p=[[0,4,'f-v'],[4,36,'f-p'],[36,68,'f-m'],[68,72,'f-t'],[72,76,'f-b'],[76,80,'f-n']];
      $('vHeader').innerHTML=p.map(([a,z,c])=>`<span class="${c}">${toHex(raw.slice(a,z))}</span>`).join('');
      const time=new Date(le32(raw,68)*1000),bits=le32(raw,72)>>>0;
      $('vFields').innerHTML=`<span class="f-v">version</span><span class="f-p">previous block</span><span class="f-m">merkle root (all transactions)</span><span class="f-t">time <em>${time.toUTCString().slice(5,22)} UTC</em></span><span class="f-b">difficulty bits <em>0x${bits.toString(16)}</em></span><span class="f-n">nonce <em>${fmt(le32(raw,76)>>>0)}</em></span>`;
    });
    const h1=sha256(raw),h2=sha256(h1),hash=toHex(rev(h2));
    await step(2,()=>{$('vH1').textContent=toHex(h1);$('vH2').textContent=toHex(h2);$('vHash').textContent=hash});
    const tgt=targetHex(le32(raw,72)>>>0),ok=BigInt('0x'+hash)<=BigInt('0x'+tgt);
    await step(3,()=>{$('vCmpH').textContent=hash;$('vCmpT').textContent=tgt;
      const z=hash.match(/^0*/)[0].length;$('vPow').textContent=ok?`✓ Valid: the hash starts with ${z} zeros and is below the target`:'✗ Proof-of-work fails'});
    const w=BigInt('0x'+hash)%BigInt(n);
    await step(4,()=>{const big=BigInt('0x'+hash).toString();
      $('vMod').innerHTML=`<span style="color:var(--dim)">hash as a number</span><br>${big}<br><span style="color:var(--dim)">divided by ${fmt(n)} leaves</span><span class="w">#${fmt(Number(w))}</span>`});
    await step(5,()=>{const e=sampleEntries(n,Number(w));
      $('vWin').innerHTML=`Ticket <b style="color:var(--gold)">#${fmt(Number(w))}</b> sits in the range #${fmt(e.start)}–#${fmt(e.end)}, bought by <b>${esc(e.who)}</b>.<br><span style="font-size:13px;color:var(--mute)">Buyer and range are sample data. The hash and the math are real.</span>`;
      $('vLink').href='https://mempool.space/block/'+hash;$('vLink').textContent=`Look up block ${fmt(b.h)} on mempool.space`});
  }catch(e){}
}
$('vRun').onclick=runVerify;$('vBlock').onchange=runVerify;$('vN').onchange=runVerify;

/* ---------- rigging calculator ---------- */
function rig(){
  const pot=+$('sPot').value,share=+$('sShare').value/100,btc=+$('sBtc').value,solp=+$('sSol').value;
  const R=3.155*btc,gain=pot*solp*share;
  $('oPot').textContent=fmt(pot)+' SOL';$('oShare').textContent=Math.round(share*100)+'%';$('oBtc').textContent='$'+fmt(btc);$('oSol').textContent='$'+fmt(solp);
  $('bGain').textContent='$'+fmt(Math.round(gain));$('bCost').textContent='$'+fmt(Math.round(R));
  const m=Math.max(gain,R);$('bGainI').style.width=(gain/m*100)+'%';$('bCostI').style.width=(R/m*100)+'%';
  const v=$('verdict');
  if(gain<R){v.className='verdict';v.textContent=`Cheating loses $${fmt(Math.round(R-gain))}`}
  else{v.className='verdict bad';v.textContent='Too tempting: HASHPOT never allows a pot this big'}
}
['sPot','sShare','sBtc','sSol'].forEach(i=>$(i).oninput=rig);

/* ---------- token allocation, FAQ, roadmap ---------- */
const alloc=[['Fair launch: anyone can buy from day one',70],['Rewards: relayers, free tickets, mega rounds (released over 24 months)',15],['Team (1-year lock, then 2 years of monthly unlocks)',10],['Liquidity pool',5]];
$('alloc').innerHTML=alloc.map(([t,p])=>`<div class="r"><div>${t}<div class="bar"><i style="width:${p}%"></i></div></div><b>${p}%</b></div>`).join('');
const faq=[
 ['What is HASHPOT, in one line?','A jackpot on Solana where a Bitcoin block hash picks the winner, so the draw can’t be rigged by us or anyone else.'],
 ['What’s a block hash?','Every ten minutes or so, Bitcoin miners race to find a special number. The winning block gets a fingerprint, its hash, that looks like 00000000000000000002819359a9…. Nobody can predict it before it’s found, and nobody can change it after.'],
 ['Why not just use a random number generator?','Because someone runs the generator. With HASHPOT the dice are rolled by the most expensive computer network on Earth, and anyone can check the result with a block explorer.'],
 ['How does Solana know what happened on Bitcoin?','Relayers copy Bitcoin block headers (80 bytes each) onto Solana. Our program re-does Bitcoin’s own checks: the proof-of-work, the link to the previous block, and the difficulty. A fake header fails, every time.'],
 ['When can I buy, and when is the draw?','A round targets a block about an hour ahead. Sales close three blocks before it. The draw happens once six more blocks are on top, roughly an hour later. Anyone can trigger the draw and earns a small tip for it.'],
 ['How is the winner paid?','Automatically, in SOL, straight from the program to the wallet that bought the winning ticket. Nobody approves it.'],
 ['What are the odds?','Your tickets divided by all tickets in the round. Buy 10 of 5,000 and your chance is 1 in 500.'],
 ['Why is there a cap on the pot?','So that cheating never pays. A miner who throws away a block loses about 3.1 BTC. We keep each pot at about a quarter of that.'],
 ['What happens if something breaks?','If a round can’t be drawn within about a day, it switches to refunds and everyone can take their SOL back.'],
 ['Can I play from anywhere?','No. Lotteries are restricted in many countries. You must be an adult where you live and it must be legal there. We block regions where it isn’t.']
];
$('faqList').innerHTML=faq.map(([q,a])=>`<details><summary>${q}</summary><div class="a">${a}</div></details>`).join('');
const road=[
 ['Phase 0','Demo + devnet',['This site','Light client + rounds on devnet','Open-source relayer'],true],
 ['Phase 1','Mainnet beta',['Independent audit','Low pot caps, upgrade keys in a multisig','Region blocking and age gate'],false],
 ['Phase 2','$HASH',['Fair launch','Buyback-and-burn keeper','Free tickets for holders'],false],
 ['Phase 3','Mega rounds',['Weekly pots fed by rollovers','Still capped under the block reward','Several blocks combined for bigger pots'],false],
 ['Phase 4','No-loss mode',['Stake SOL, keep your deposit','Only the staking yield is the prize','Bitcoin still picks the winner'],false]
];
$('roadList').innerHTML=road.map(([p,t,items,now])=>`<div class="ph${now?' now':''}">${now?'<span class="badge">Now</span>':''}<small>${p}</small><h3>${t}</h3><ul>${items.map(i=>`<li>${i}</li>`).join('')}</ul></div>`).join('');

/* ---------- boot ---------- */
newRound();renderHistory();renderLB();rig();
// prime the hero with the most recent sample draw
const last=S.history[0];
heroBlock(last.H,last.hash,{n:last.tickets,w:last.w,who:last.who,payout:+(last.pot*.9).toFixed(2)});
scheduleBlock();
// run the verifier once when it scrolls into view
const vio=new IntersectionObserver(([e])=>{if(e.isIntersecting){runVerify();vio.disconnect()}},{threshold:.15});vio.observe($('verify'));
}
