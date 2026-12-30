(()=>{
 async function sample(v){
   if(!v||v.paused||!v.captureStream)throw Error('Нет доступа к звуку. Включите видео или смените плеер.')
   const tracks=v.captureStream().getAudioTracks()
   if(!tracks.length||tracks[0].muted)throw Error('Плеер не передаёт звук. Попробуйте AniLiberty.')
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
 let video,config,restored=false,last='',block=false,suppressUntil=0,pauseTimer=0;
 let pendingControl=null,desiredPlaying=null,programmaticSeek=false,lastAutoKick=0;
 const ad=/^(?:[^.]+\.)*(?:doubleclick\.net|googlesyndication\.com|googleadservices\.com|adfox\.ru|adservice\.google\.com|adriver\.ru|ad\.mail\.ru|imasdk\.googleapis\.com|an\.yandex\.ru)$/i;
 const blocked=url=>{try{return block&&ad.test(new URL(url,location.href).hostname)}catch{return false}};
 const fetchOriginal=window.fetch;
 window.fetch=function(input,...args){
   if(blocked(input.url||input))return Promise.reject(new TypeError('Filtered'));
   return fetchOriginal.call(this,input,...args)
 };
 const open=XMLHttpRequest.prototype.open;
 XMLHttpRequest.prototype.open=function(method,url,...args){
   if(blocked(url))throw new Error('Filtered');
   return open.call(this,method,url,...args)
 };
 function isSuppressed(){
   return programmaticSeek||performance.now()<suppressUntil;
 }
 function emitEvent(kind,v){
   if(!config||!v||isSuppressed())return;
   desiredPlaying=!v.paused&&!v.ended;
   parent.postMessage({aniEvent:kind,pos:v.currentTime,dur:v.duration,paused:v.paused,ended:v.ended},config.origin);
 }
 function tryKickPlayer(){
   const now=performance.now();
   if(now-lastAutoKick<1500)return;
   lastAutoKick=now;
   const btn=document.querySelector('.plyr__control--overlaid, button[data-plyr="play"], .play-btn, .vjs-big-play-button, .fp-play, .play');
   if(btn&&typeof btn.click==='function'){
     try{btn.click()}catch{}
   }
 }
 function applyControlToVideo(v,command){
   if(!v||!command)return;
   const targetPlaying=typeof command.playing==='boolean'?command.playing:null;
   if(targetPlaying!==null)desiredPlaying=targetPlaying;
   const targetPos=Number.isFinite(command.pos)?Math.max(0,command.pos):null;
   const threshold=command.force?0.3:(targetPlaying?1.2:0.35);
   const needsSeek=targetPos!==null&&v.readyState>=1&&(!Number.isFinite(v.duration)||targetPos<v.duration-0.5)&&Math.abs(v.currentTime-targetPos)>threshold;
   suppressUntil=performance.now()+1400;
   if(needsSeek){
     programmaticSeek=true;
     try{v.currentTime=targetPos}catch{programmaticSeek=false}
     setTimeout(()=>{programmaticSeek=false},2200);
   }
   if(targetPlaying===true){
     if(v.paused){
       const p=v.play();
       if(p&&typeof p.catch==='function')p.catch(()=>{});
     }
   }else if(targetPlaying===false){
     if(!v.paused)v.pause();
   }
   if(Number.isFinite(command.rate)&&command.rate>0.5&&command.rate<2.0&&Math.abs(v.playbackRate-command.rate)>0.005){
     v.playbackRate=command.rate;
   }
 }
 function bindVideo(v){
   if(v.__aniBound)return;
   v.__aniBound=true;
   v.addEventListener('play',()=>{
     if(pauseTimer){clearTimeout(pauseTimer);pauseTimer=0;}
     if(isSuppressed()){
       if(desiredPlaying===false&&!v.paused){
         suppressUntil=performance.now()+700;
         v.pause();
       }
       return;
     }
     emitEvent('play',v);
   });
   v.addEventListener('pause',()=>{
     if(pauseTimer)clearTimeout(pauseTimer);
     pauseTimer=setTimeout(()=>{
       pauseTimer=0;
       if(v.paused&&!v.seeking&&!isSuppressed())emitEvent('pause',v);
     },160);
   });
   v.addEventListener('seeked',()=>{
     if(pauseTimer){clearTimeout(pauseTimer);pauseTimer=0;}
     if(programmaticSeek){
       programmaticSeek=false;
       suppressUntil=Math.max(suppressUntil,performance.now()+650);
       if(desiredPlaying===false&&!v.paused)v.pause();
       return;
     }
     emitEvent('seeked',v);
   });
 }
 function findMainVideo(){
   const all=[...document.querySelectorAll('video')];
   const ready=all.filter(x=>x.readyState>=1&&Number.isFinite(x.duration)&&x.duration>=60)
     .sort((a,b)=>b.duration-a.duration);
   return ready[0]||null;
 }
 function tick(){
   if(!config)return;
   const v=findMainVideo();
   if(!v){
     if(pendingControl&&pendingControl.playing===true)tryKickPlayer();
     return;
   }
   if(v!==video){video=v;restored=false;bindVideo(v)}
   if(!restored){
     restored=true;
     suppressUntil=performance.now()+1400;
     if(Number.isFinite(config.volume))v.volume=config.volume;
     if(typeof config.isMuted==='boolean')v.muted=config.isMuted;
     if(Number.isFinite(config.playbackRate)&&config.playbackRate>0)v.playbackRate=config.playbackRate;
     if(pendingControl){
       const ctrl=pendingControl;
       pendingControl=null;
       applyControlToVideo(v,ctrl);
     }else{
       if(config.pos>0&&config.pos<v.duration-0.5){
         programmaticSeek=true;
         try{v.currentTime=config.pos}catch{programmaticSeek=false}
         setTimeout(()=>{programmaticSeek=false},2200);
       }
       if(config.playing===false){
         desiredPlaying=false;
         if(!v.paused)v.pause();
       }else if(config.playing===true){
         desiredPlaying=true;
         if(v.paused)v.play().catch(()=>{});
       }
     }
   }else if(pendingControl){
     const ctrl=pendingControl;
     pendingControl=null;
     applyControlToVideo(v,ctrl);
   }
   const msg={aniTime:true,seeking:v.seeking,pos:v.currentTime,dur:v.duration,paused:v.paused,ended:v.ended,volume:v.volume,isMuted:v.muted,playbackRate:v.playbackRate,suppressed:isSuppressed()};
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
     config={...e.data,origin:e.origin};block=config.block;
     if(typeof config.playing==='boolean')desiredPlaying=config.playing;
     tick()
   }
   if(video&&Number.isFinite(e.data?.aniSeek)){
     suppressUntil=performance.now()+1100;
     programmaticSeek=true;
     try{video.currentTime=e.data.aniSeek}catch{programmaticSeek=false}
     setTimeout(()=>{programmaticSeek=false},2000);
   }
   if(e.data?.aniControl){
     const command=e.data.aniControl;
     if(typeof command.playing==='boolean')desiredPlaying=command.playing;
     const v=video&&video.readyState>=1?video:findMainVideo();
     if(v){
       if(v!==video){video=v;bindVideo(v)}
       pendingControl=null;
       applyControlToVideo(v,command);
     }else{
       pendingControl=command;
       if(command.playing===true)tryKickPlayer();
     }
   }
 });
 setInterval(tick,300);
 parent.postMessage({aniReady:true},'*')
})();
