(()=>{
 async function sample(v){
   if(!v||v.paused||!v.captureStream)throw Error('Нет доступа к звуку. Включите видео или смените плеер.')
   const tracks=v.captureStream().getAudioTracks()
   if(!tracks.length||tracks[0].muted)throw Error('Плеер не передаёт звук. Попробуйте другой плеер.')
   try{
     const recorder=new MediaRecorder(new MediaStream(tracks),{mimeType:'audio/webm;codecs=opus',audioBitsPerSecond:96000})
     return await new Promise((resolve,reject)=>{
       const chunks=[]
       recorder.ondataavailable=e=>chunks.push(e.data)
       recorder.onerror=()=>reject(Error('Ошибка записи'))
       recorder.onstop=()=>{
         const reader=new FileReader()
         reader.onload=()=>resolve(String(reader.result).split(',')[1])
         reader.onerror=()=>reject(Error('Ошибка обработки звука'))
         reader.readAsDataURL(new Blob(chunks,{type:'audio/webm'}))
       }
       recorder.start()
       setTimeout(()=>{if(recorder.state!=='inactive')recorder.stop()},10000)
     })
   }finally{tracks.forEach(t=>t.stop())}
 }
 if(window===top){window.aniSample=sample;return}
 let video,config,restored=false,last='',block=true,suppressUntil=0,pauseTimer=0;
 const ad=/^(?:[^.]+\.)*(?:doubleclick\.net|googlesyndication\.com|googleadservices\.com|adfox\.ru|adservice\.google\.com|adriver\.ru|ad\.mail\.ru|imasdk\.googleapis\.com|an\.yandex\.ru|mc\.yandex\.ru|exoclick\.com|popads\.net|propellerads\.com|adsterra\.com|hilltopads\.net|mgid\.com|marketgid\.com|clickadu\.com|octoclick\.com|bidvertiser\.com|juicyads\.com|pushame\.com|vast\.|vpaid\.|betboom|1xbet|fonbet|winline|melbet|mostbet|pin-up|vulkan|azino)/i;
 const blocked=url=>{try{const u=new URL(url,location.href);return block&&(ad.test(u.hostname)||/\/vast|\/vpaid|preroll|popunder|\/ads\//i.test(u.pathname))}catch{return false}};
 const openWin=window.open;
 window.open=function(...args){if(block)return null;return openWin.apply(this,args)};
 const fetchOriginal=window.fetch;
 window.fetch=function(input,...args){
   if(blocked(input?.url||input))return Promise.reject(new TypeError('Filtered'));
   return fetchOriginal.call(this,input,...args)
 };
 const open=XMLHttpRequest.prototype.open;
 XMLHttpRequest.prototype.open=function(method,url,...args){
   if(blocked(url))throw new Error('Filtered');
   return open.call(this,method,url,...args)
 };
 function emitEvent(kind,v){
   if(!config||!v||performance.now()<suppressUntil)return;
   parent.postMessage({aniEvent:kind,pos:v.currentTime,dur:v.duration,paused:v.paused,ended:v.ended},config.origin);
 }
 function bindVideo(v){
   if(v.__srBound)return;
   v.__srBound=true;
   v.addEventListener('play',()=>{
     if(pauseTimer){clearTimeout(pauseTimer);pauseTimer=0;}
     emitEvent('play',v);
   });
   v.addEventListener('pause',()=>{
     if(pauseTimer)clearTimeout(pauseTimer);
     pauseTimer=setTimeout(()=>{
       pauseTimer=0;
       if(v.paused&&!v.seeking)emitEvent('pause',v);
     },140);
   });
   v.addEventListener('seeked',()=>{
     if(pauseTimer){clearTimeout(pauseTimer);pauseTimer=0;}
     emitEvent('seeked',v);
   });
 }
 function tick(){
   if(!config)return;
   const v=[...document.querySelectorAll('video')].filter(x=>x.readyState>=1&&Number.isFinite(x.duration)&&x.duration>0)
    .sort((a,b)=>b.duration-a.duration)[0];
   if(!v||v.duration<60)return;
   if(v!==video){video=v;restored=false;bindVideo(v)}
   if(!restored){
     restored=true;
     suppressUntil=performance.now()+1100;
     if(config.pos>0&&config.pos<v.duration-0.5)v.currentTime=config.pos;
     if(Number.isFinite(config.volume))v.volume=config.volume;
     if(typeof config.isMuted==='boolean')v.muted=config.isMuted;
     if(Number.isFinite(config.playbackRate)&&config.playbackRate>0)v.playbackRate=config.playbackRate;
     if(config.playing===false&&!v.paused)v.pause();
   }
   const msg={aniTime:true,seeking:v.seeking,pos:v.currentTime,dur:v.duration,paused:v.paused,ended:v.ended,volume:v.volume,isMuted:v.muted,playbackRate:v.playbackRate,suppressed:performance.now()<suppressUntil};
   const key=JSON.stringify(msg);
   if(key!==last){last=key;parent.postMessage(msg,config.origin)}
 }
 addEventListener('message',e=>{
   if(e.source!==parent||!/^http:\/\/(127\.0\.0\.1|localhost):\d+$/.test(e.origin))return;
   if(e.data?.musicRequest&&config){
     const id=e.data.musicRequest
     sample(video).then(audio=>parent.postMessage({id,audio},e.origin))
       .catch(err=>parent.postMessage({id,error:err.message},e.origin))
   }
   if(e.data?.aniSetup){
     config={...e.data,origin:e.origin};block=config.block!==false;
     tick()
   }
   if(video&&Number.isFinite(e.data?.aniSeek)){
     suppressUntil=performance.now()+900;
     video.currentTime=e.data.aniSeek;
   }
   if(video&&e.data?.aniControl){
     const command=e.data.aniControl;
     suppressUntil=performance.now()+1000;
     const threshold=command.force?0.3:(command.playing?1.5:0.4);
     if(Number.isFinite(command.pos)&&Math.abs(video.currentTime-command.pos)>threshold)video.currentTime=command.pos;
     if(command.playing===true&&video.paused)video.play().catch(()=>{});
     if(command.playing===false&&!video.paused)video.pause();
   }
 });
 setInterval(tick,350);
 parent.postMessage({aniReady:true},'*')
})();
