const {chromium}=require('playwright');const fs=require('fs');const path=require('path');
(async()=>{const jobs=JSON.parse(fs.readFileSync(process.argv[2]));const b=await chromium.launch();const p=await b.newPage();
for(const j of jobs){await p.setViewportSize({width:j.w,height:j.h});const d=fs.readFileSync(j.svg).toString('base64');
fs.mkdirSync(path.dirname(j.png),{recursive:true});
await p.setContent(`<html><body style="margin:0;background:transparent"><img id=i src="data:image/svg+xml;base64,${d}" style="width:${j.w}px;height:${j.h}px;display:block"></body></html>`);
await p.waitForFunction(()=>document.getElementById('i').complete);await p.screenshot({path:j.png,omitBackground:true});}
await b.close();console.log('done',jobs.length)})();
