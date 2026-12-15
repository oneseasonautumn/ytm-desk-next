//! Authenticated Connect peers only. Paths are derived locally, never supplied by peers.
use super::*;
use crate::catalog::valid_id;
use std::{collections::BTreeMap,sync::{Mutex,atomic::{AtomicU64,Ordering}},time::{Instant,SystemTime}};
use tauri::Emitter;

static REVISION: AtomicU64 = AtomicU64::new(1);
pub fn changed(){ REVISION.fetch_add(1,Ordering::Relaxed); }
pub fn revision()->u64{REVISION.load(Ordering::Relaxed)}
static FAVORITES: Mutex<Option<Vec<Song>>> = Mutex::new(None);
#[tauri::command]
pub(crate) fn publish_favorites(songs:Vec<Song>) {
    if let Ok(mut fav)=FAVORITES.lock(){ *fav=Some(songs.into_iter().filter(|s|valid_id(&s.id)).take(5000).collect()); }
}

fn favorites(app:&AppHandle, input:&str)->Result<Value,String>{
    let added:Vec<Song>=serde_json::from_str(input).map_err(|_|"收藏格式错误")?;
    let mut guard=FAVORITES.lock().map_err(|_|"收藏暂不可用")?;
    let songs=guard.as_mut().ok_or("收藏尚未加载")?;
    let mut seen:HashSet<_>=songs.iter().map(|s|s.id.clone()).collect();
    let mut new=vec![];
    for mut s in added.into_iter().take(500) {
        if !valid_id(&s.id) || s.title.len()>512 || s.detail.len()>512 || !seen.insert(s.id.clone()){continue}
        s.cover=format!("https://i.ytimg.com/vi/{}/hqdefault.jpg",s.id);
        new.push(s);
    }
    if !new.is_empty(){
        app.emit_to("main","favorites-synced",&new).map_err(|e|e.to_string())?;
        songs.extend(new);
    }
    Ok(json!({"items":songs.iter().take(500).map(|s|json!({"id":s.id,"title":s.title.chars().take(120).collect::<String>(),"detail":s.detail.chars().take(100).collect::<String>()})).collect::<Vec<_>>() }))
}

#[derive(Clone,Default)]
struct Entry {
    id:String, updated:String, legacy:Vec<String>, enriched:Vec<(String,PathBuf)>,
}
type Index=BTreeMap<String,Entry>;
static INDEX:Mutex<Option<(Instant,Index)>>=Mutex::new(None);
fn touch<'a>(idx:&'a mut Index,id:&str,modified:SystemTime)->&'a mut Entry{
    let entry=idx.entry(video_hash(id)).or_default();
    entry.id=id.into();
    let stamp=chrono::DateTime::<chrono::Utc>::from(modified).to_rfc3339_opts(chrono::SecondsFormat::Millis,true);
    if stamp>entry.updated {entry.updated=stamp;}
    entry
}

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Header { video_id:String, version_id:Option<String> }
fn scan(dir:&Path)->Index{
    let mut index=Index::new();
    if let Some(doc)=read_json(&dir.join("index.json"),15_000_000) {
        if let Some(entries)=doc["entries"].as_object(){
            for (key,row) in entries {
                if key.len()!=64 || !key.bytes().all(|c|c.is_ascii_hexdigit()){continue}
                let Some(id)=row["entry"]["videoId"].as_str().filter(|id|valid_id(id)) else {continue};
                if let Ok(stamp)=fs::metadata(dir.join(format!("{key}.json"))).and_then(|m|m.modified()){
                    touch(&mut index,id,stamp).legacy.push(key.clone());
                }
            }
        }
    }
    for file in fs::read_dir(dir).into_iter().flatten().flatten(){
        let name=file.file_name();
        let name=name.to_string_lossy();
        if !name.ends_with(".json") || !(name.starts_with("next_") || name.starts_with("enriched_") || name.starts_with("mobile_")) {continue}
        let Ok(meta)=file.metadata() else {continue};
        if meta.len()>8_000_000 || !meta.is_file(){continue}
        let Ok(bytes)=fs::read(file.path()) else {continue};
        let Ok(head)=serde_json::from_slice::<Header>(&bytes) else {continue};
        if !valid_id(&head.video_id){continue}
        let entry=touch(&mut index,&head.video_id,meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        if let Some(version)=head.version_id {entry.enriched.push((version,file.path()));}
    }
    index
}

fn mobile_path(dir:&Path,id:&str)->PathBuf {dir.join(format!("mobile_{}.json",video_hash(id)))}
pub(super) fn mobile(dir:&Path,id:&str)->Option<Version>{
    let doc=read_json(&mobile_path(dir,id),600_000)?;
    serde_json::from_value(doc["version"].clone()).ok()
}
fn store_mobile(dir:&Path,id:&str,input:&str)->Result<Value,String>{
    if !valid_id(id) || input.len()>500_000{return Err("无效歌曲或歌词过大".into())}
    let doc:Value=serde_json::from_str(input).map_err(|_|"歌词格式错误")?;
    let lines:Vec<Lyric>=serde_json::from_value(doc["lines"].clone()).map_err(|_|"歌词行格式错误")?;
    if lines.is_empty() || lines.len()>1500 || lines.iter().any(|l|l.text.len()>24000 || !(0.0..=86400.0).contains(&l.time) ||
        l.words.iter().chain(l.romanization_words.iter()).any(|w|!(0.0..=86400.0).contains(&w.start) || !(w.start..=86400.0).contains(&w.end))) {
        return Err("无效歌词时间或行数".into())
    }
    let label=|k:&str|doc[k].as_str().unwrap_or("").chars().take(160).collect::<String>();
    let version=Version{id:"mobile:cache".into(),name:format!("Android · {}",label("name")),synced:doc["synced"]==true,lines};
    let out=json!({"videoId":id,"title":label("title"),"detail":label("detail"),"version":version});
    fs::create_dir_all(dir).map_err(|e|e.to_string())?;
    crate::resume::write(&mobile_path(dir,id), &serde_json::to_vec(&out).map_err(|e|e.to_string())?)?;
    changed();
    Ok(json!({"saved":true}))
}

fn document(id:&str,title:&str,artist:&str,updated:&str,v:&Version)->Value{
    let rows:Vec<_>=v.lines.iter().map(|l|{
        let mut row=json!({"text":l.text,"translation":l.translation,"romanization":l.romanization,
            "words":l.words,"romanizationWords":l.romanization_words,"voice":l.voice,"background":l.background});
        if v.synced {row["start"]=json!(l.time);}
        row
    }).collect();
    json!({"schema":1,"id":video_hash(id),"updatedAt":updated,"track":{"id":id,"title":title,"artist":artist},
        "original":{"source":v.name,"lines":rows}})
}

pub fn request(app:&AppHandle,event:&Value)->Result<Value,String>{
    let action=event["action"].as_str().unwrap_or("");
    let key=event["id"].as_str().unwrap_or("");
    let data=event["context"].as_str().unwrap_or("");
    if action=="favorites-sync" {return favorites(app,data)}
    let dir=cache_dir(app).ok_or("无法读取缓存目录")?;
    if action=="lyrics-put" {return store_mobile(&dir,key,data)}
    let page=action=="lyrics-cache-page";
    let record=action=="lyrics-cache-record";
    if !page && !record && !valid_id(key){return Err("无效歌曲".into())}
    let entry={
        let mut cached=INDEX.lock().map_err(|_|"缓存索引暂不可用")?;
        if cached.is_none() || (page && key.is_empty()) || (!page && !record && cached.as_ref().is_some_and(|(t,_)|t.elapsed().as_secs()>60)){
            *cached=Some((Instant::now(),scan(&dir)));
        }
        let idx=&cached.as_ref().unwrap().1;
        if page {
            use std::ops::Bound::*;
            let mut iter=idx.range::<str,_>((Excluded(key),Unbounded));
            let rows:Vec<_>=iter.by_ref().take(100).map(|(k,e)|json!({"id":k,"videoId":e.id,"updatedAt":e.updated})).collect();
            let next=if iter.next().is_some(){rows.last().map(|r|r["id"].clone())}else{None};
            return Ok(json!({"entries":rows,"next":next}))
        }
        if record {idx.get(key).cloned().ok_or("缓存已变更")?}
        else {idx.get(&video_hash(key)).cloned().unwrap_or_else(||Entry{id:key.into(),..Default::default()})}
    };
    let id=&entry.id;
    let base=read_json(&dir.join(format!("next_{}.json",video_hash(id))),8_000_000)
        .or_else(||read_json(&mobile_path(&dir,id),600_000)).unwrap_or_default();
    let mut versions:Vec<Version>=serde_json::from_value(base["versions"].clone()).unwrap_or_default();
    versions.retain(|v|v.id!="mobile:cache");
    versions.extend(mobile(&dir,id));
    for file in entry.legacy.iter().take(12){
        let path=dir.join(format!("{file}.json"));
        versions.extend(legacy_entry(&path,file));
    }
    let mut seen=HashSet::new();
    versions.retain(|v|!v.lines.is_empty() && v.lines.len()<=1500 && seen.insert(v.id.clone()));
    versions.sort_by_key(|v|(!v.lines.iter().any(|l|!l.words.is_empty()),!v.synced));
    if action=="lyrics-select" {
        if !data.is_empty() && !seen.contains(data){return Err("歌词来源已变更".into())}
        save_source_choice(app,id,Some(data));
        app.emit_to("main","desktop-lyric-selected",json!({"id":id,"key":data})).map_err(|e|e.to_string())?;
        changed();
    }
    let selected=load_source_choice(app,id).unwrap_or_default();
    let mut result=json!({"selected":selected,"revision":revision(),"pending":false});
    if action=="lyrics-sources" {
        result["sources"]=json!(versions.iter().map(|v|json!({"key":v.id,"name":v.name,"lines":v.lines.len(),
            "synced":v.synced,"wordSynced":v.lines.iter().any(|l|!l.words.is_empty())})).collect::<Vec<_>>());
    } else if let Some(index)=versions.iter().position(|v|v.id==map_source_key_to_version_id(&selected)).or_else(||(!versions.is_empty()).then_some(0)){
        let v=&mut versions[index];
        for (version,path) in &entry.enriched {
            if *version!=v.id {continue}
            let Some(extra)=read_json(path,8_000_000) else {continue};
            let Ok(lines)=serde_json::from_value::<Vec<Lyric>>(extra["lines"].clone()) else {continue};
            if lines.len()==v.lines.len() && lines.iter().zip(&v.lines).all(|(a,b)|a.text==b.text){
                for (row,add) in v.lines.iter_mut().zip(lines) {
                    if row.translation.is_empty(){row.translation=add.translation;}
                    if row.romanization.is_empty(){row.romanization=add.romanization;row.romanization_words=add.romanization_words;}
                }
            }
        }
        let doc=document(id,base["title"].as_str().unwrap_or(""),base["detail"].as_str().unwrap_or(""),&entry.updated,v);
        if doc.to_string().len()>6_000_000 {return Err("歌词文件过大".into())}
        result["document"]=doc;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_exchange_preserves_seconds_and_text(){
        let dir=tempfile::tempdir().unwrap();
        let id="01234567890";
        let input=json!({"synced":true,"lines":[{"time":1.25,"text":"abc","translation":"译文","words":[{"start":1.25,"end":1.5,"text":"ab"}]}]});
        assert!(store_mobile(dir.path(),"../invalid",&input.to_string()).is_err());
        store_mobile(dir.path(),id,&input.to_string()).unwrap();
        let idx=scan(dir.path());
        let v=mobile(dir.path(),id).unwrap();
        let out=document(id,"","",&idx[&video_hash(id)].updated,&v);
        assert_eq!(out["original"]["lines"][0]["start"],1.25);
        assert_eq!(out["original"]["lines"][0]["translation"],"译文");
        assert_eq!(out["original"]["lines"][0]["words"][0]["end"],1.5);
    }
}
