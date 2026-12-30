use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};

const SCENES: &[(u16,u32,&str,&str,&str)] = &[
    (1, 259, "Хозяин озера", "Гон поймал легендарную рыбу и выполнил условие Мито.", "🐟"),
    (1, 395, "Начало пути", "Гон дал Мито обещание перед отъездом.", "🌱"),
    (3, 1085, "Номер 99", "Среди участников экзамена появился Киллуа.", "⚡"),
    (4, 932, "Начало дружбы", "Гон и Киллуа решили угостить друг друга обедом.", "🤝"),
    (16, 1258, "Неоплаченный долг", "Хисока оставил Гону свой жетон до следующего поединка.", "🃏"),
    (20, 200, "Лицензированный охотник", "Сатоц объявил Гону, что экзамен сдан.", "🪪"),
    (25, 849, "За другом на край света", "Гон и Киллуа снова вместе.", "💚"),
    (27, 985, "Незримая сила", "Винг запретил Дзуси использовать Рэн.", "🥋"),
    (28, 1168, "Пробуждение", "Гон и Киллуа узнали, как удерживать ауру с помощью Тэн.", "🔥"),
    (35, 1305, "Один точный удар", "Гон сумел попасть Хисоке в лицо.", "👊"),
    (36, 1268, "Долг возвращён", "Жетон № 44 вернулся к Хисоке.", "44"),
    (47, 995, "Цепи возмездия", "Курапика раскрыл силу своих цепей.", "⛓️"),
    (47, 1183, "Минус одна лапа", "Поединок с Увогином закончился его гибелью.", "🕷️"),
    (58, 1013, "Последнее воспоминание", "Пакунода передала товарищам воспоминания ценой жизни.", "💔"),
    (60, 1309, "Добро пожаловать в игру", "Гон ступил на Остров жадности.", "🎮"),
    (71, 545, "Командная работа", "Команда Гона победила Рейзора в вышибалах.", "🏐"),
    (75, 950, "Игра пройдена", "Greed Island пройдена.", "🏆"),
    (76, 457, "Безумные слоты", "Кайт представился и рассказал о своём учителе.", "🎰"),
    (85, 1320, "Цена беспечности", "Раскрылась судьба Кайта после встречи с Питу.", "🩸"),
    (94, 665, "Свободная воля", "Киллуа извлёк иглу Иллуми.", "🪡"),
    (103, 160, "Непобедимая", "Король встретил чемпионку по гунги.", "♟️"),
    (111, 395, "Штурм дворца", "Обратный отсчёт закончился. Операция началась.", "🐉"),
    (116, 1290, "Один час", "Гон согласился ждать окончания лечения.", "⏳"),
    (126, 1158, "Имя короля", "Нетеро назвал Королю его имя.", "👑"),
    (126, 1315, "Роза бедняков", "Раскрыто последнее оружие Нетеро.", "🌹"),
    (131, 539, "Забери всё", "Гон поставил на кон всё своё будущее.", "🖤"),
    (135, 1397, "Ты ещё здесь?", "Меруэм и Комуги провели последние мгновения вместе.", "♟️"),
    (140, 1304, "От имени друга", "Леорио ударил Джина в зале собраний.", "👊"),
    (147, 1282, "Разные дороги", "Гон и Киллуа попрощались, оставшись друзьями.", "💔"),
    (148, 515, "Цель всей жизни", "Гон встретился с Джином на Мировом древе.", "🌳"),
    (148, 1399, "Наслаждайся обходными путями", "Просмотрены все 148 серий. Получена рамка «Мировое древо».", "💎"),
];
pub const TOTAL:usize=SCENES.len();
#[derive(Clone,Debug,Serialize,Deserialize,Default)]
pub struct Journal {
    awards:BTreeMap<usize,String>,
    complete:BTreeSet<u16>,
    ranges:BTreeMap<u16,Vec<(u32,u32)>>,
    finale:bool,
}
#[derive(Deserialize)]
pub struct Segment {
    pub episode:u16,
    pub start:u32,
    pub end:u32,
    pub duration:u32,
}
impl Journal {
    pub fn items(&self)->Vec<Value>{
        self.awards.iter().filter_map(|(&i,date)|{
            let &(ep,at,title,description,icon)=SCENES.get(i)?;
            Some(json!({"id":format!("hxh-{i}"),"episode":ep,"seconds":at,"title":title,
                "description":description,"icon":icon,"category":"Hunter × Hunter (2011)",
                "rarity":if i==TOTAL-1 {"legendary"} else {"common"},
                "unlocked":true,"unlocked_at":date,"progress":1,"target":1}))
        }).collect()
    }
    pub fn count(&self)->usize{self.complete.len()}
    pub fn record(&mut self,s:Segment)->Vec<Value>{
        let ep=s.episode;
        let mut fresh=vec![];
        if !self.complete.contains(&ep){
            let ranges=self.ranges.entry(ep).or_default();
            ranges.push((s.start,s.end));
            ranges.sort_unstable();
            let mut merged:Vec<(u32,u32)>=vec![];
            for &(a,b) in ranges.iter(){
                if let Some(last)=merged.last_mut(){
                    if a<=last.1+100 {last.1=last.1.max(b);continue}
                }
                merged.push((a,b));
            }
            let watched:u32=merged.iter().map(|(a,b)|b-a).sum();
            *ranges=merged;
            if watched*100>=s.duration*85 {
                self.complete.insert(ep);
                self.ranges.remove(&ep);
            }
        }
        for (i,&(episode,at,..)) in SCENES.iter().enumerate(){
            let hit=episode==ep && s.start<=at*1000 && s.end>=at*1000;
            let earned=if i==TOTAL-1{
                self.finale|=hit;
                self.finale && (1..=148).all(|n|self.complete.contains(&n))
            }else{hit};
            if earned && !self.awards.contains_key(&i){
                self.awards.insert(i,chrono::Utc::now().to_rfc3339());
                fresh.push(format!("hxh-{i}"));
            }
        }
        if fresh.is_empty(){return vec![]}
        self.items().into_iter().filter(|v|fresh.iter().any(|key|v["id"]==key.as_str())).collect()
    }
}
