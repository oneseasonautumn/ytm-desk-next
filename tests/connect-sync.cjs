'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const {randomBytes,createCipheriv,createDecipheriv}=require('node:crypto');
const http=require('node:http');
const os=require('node:os');
const {startConnect}=require('../src-tauri/connect/connect.cjs');
const pairing=require('../src-tauri/connect/connect-pairing.cjs');

test('Connect keeps encrypted queue and library payloads intact and rejects invalid peers', async t=>{
  let handle;
  t.mock.method(os,'networkInterfaces',()=>({lan:[{address:'192.168.1.2',family:'IPv4'}]}));
  t.mock.method(http,'createServer',fn=>{
    handle=fn;
    return {once(){}, listen(port,ip,cb){cb()}, address(){return {port:12345}},close(){},closeAllConnections(){}};
  });
  t.mock.method(pairing,'advertise',async()=>()=>{});
  const key=randomBytes(32);
  const server=await startConnect(async(action,id,value,context)=>({action,id,value,context}),{getKey:peer=>peer==='test'?key:null});
  t.after(()=>server.close());
  const send=async(data,peer='test')=>{
    const nonce=randomBytes(12);
    const enc=createCipheriv('aes-256-gcm',key,nonce);
    enc.setAAD(Buffer.from('ytm-connect-v1'));
    const packet=Buffer.concat([nonce,enc.update(JSON.stringify({...data,time:Date.now()})),enc.final(),enc.getAuthTag()]);
    const req={headers:{'content-length':packet.length,'x-ytm-peer':peer},method:'POST',url:'/connect/v1',
      socket:{remoteAddress:'192.168.1.3'},async *[Symbol.asyncIterator](){yield packet}};
    let status,reply;
    await handle(req,{writeHead(code){status=code},end(body){reply=body}});
    if(status!==200)return status;
    const dec=createDecipheriv('aes-256-gcm',key,reply.subarray(0,12));
    dec.setAAD(nonce);
    dec.setAuthTag(reply.subarray(-16));
    return JSON.parse(Buffer.concat([dec.update(reply.subarray(12,-16)),dec.final()]));
  };
  const id='01234567890';
  for(const action of ['receive','lyrics-put','favorites-sync']){
    const context=JSON.stringify({items:Array(100).fill({id,title:'音乐测试'.repeat(20)})});
    const response=await send({action,id,value:100,context});
    assert.equal(response.state?.context,context);
  }
  assert.equal(await send({action:'lyrics-cache-page'},'unknown'),401);
  assert.equal((await send({action:'lyrics-put',id:'bad',context:'{}'})).error,'Invalid track');
  assert.equal((await send({action:'lyrics-cache-record',id:'../bad'})).error,'Invalid cache key');
  assert.ok((await send({action:'lyrics-cache-record',id:'a'.repeat(64)})).ok);
  assert.equal(server.hasWatchers(),false);
});
