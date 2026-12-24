//! 青花与柠檬 — from office/: cargo run -p rust-design --example lemon_wash -- ../artwork/lemon-wash
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use rust_design::{ArtboardPreset, BrushPresetId, DesignDocument, DesignNode, DesignStepBookmark,
    NodeKind, Rgba8, SourceScript, TILE_SIZE, TiledBitmap, export_png, load_qdesign, save_qdesign,
    raster::PressureProfile};
use std::{fs, path::Path, f32::consts::TAU};
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};

const S:f32=1.25;
const W:u32=1600;
const H:u32=1200;
const BLUE:u32=0x123e83;
const INK:u32=0x082855;
const PAPER:u32=0xfffcf2;
type Pt=(i32,i32);
fn rgb(c:u32)->Rgba8 {Rgba8::new((c>>16) as u8,(c>>8) as u8,c as u8,255)}
fn curve(points:&[Pt],closed:bool)->Vec<[f32;2]> {
    let n=points.len() as i32;
    let get=|i:i32| {let (x,y)=points[if closed {i.rem_euclid(n)}else{i.clamp(0,n-1)} as usize];[x as f32*S,y as f32*S]};
    let mut v=vec![get(0)];
    for i in 0..(if closed {n}else{n-1}) {
        let [a,b,c,d]=[i-1,i,i+1,i+2].map(get);
        let count=(((b[0]-c[0]).hypot(b[1]-c[1]))/3.).ceil().max(2.) as i32;
        for j in 1..=count {
            let t=j as f32/count as f32;
            v.push(std::array::from_fn(|k| b[k]+0.5*t*(c[k]-a[k]+t*(2.*a[k]-5.*b[k]+4.*c[k]-d[k]+t*(3.*(b[k]-c[k])+d[k]-a[k])))));
        }
    }
    v
}
struct Studio {doc:DesignDocument, paint:TiledBitmap, wet:bool, seed:u32, count:u32, tip:PressureProfile}
impl Studio {
    fn rand(&mut self)->f32 {self.seed=self.seed.wrapping_mul(1664525).wrapping_add(1013904223); (self.seed>>8) as f32/16777216.}
    fn wash(&mut self,c:u32,a:i32,r:i32,water:i32,pts:&[Pt]) {
        let mut brush=BrushPresetId::Watercolor.default_settings();
        brush.radius=(r.abs() as f32*S).min(126.);
        brush.spacing=0.18;
        brush.scatter=0.;
        brush.grain=0.66;
        brush.opacity=a as f32/100.;
        brush.wet_mix=if self.wet {water as f32/100.}else{0.};
        let mut color=rgb(c);
        if a<8 {color.a=(a*31) as u8;}
        let stroke=curve(pts,false);
        self.paint.stroke_path_with_dynamics(&stroke,&brush,None,color,false,false,(r<0).then_some(&self.tip));
        self.count+=1;
    }
    fn flecks(&mut self,c:u32,(x,y):Pt,w:i32,h:i32,n:i32,size:f32){
        for _ in 0..n {
            let t=self.rand()*TAU;
            let d=self.rand().sqrt();
            let pos=(x+(d*w as f32*t.cos()) as i32,y+(d*h as f32*t.sin()) as i32);
            let a=(15.+self.rand()*57.) as i32;
            let r=(1.+self.rand().powi(4)*size) as i32;
            self.wash(c,a,r,35,&[pos]);
        }
    }
    // A cut paper reserve for opaque subjects. Keep the paper visible through each glaze.
    fn reserve(&mut self,outline:&[Pt],paper:Option<u32>){
        let pts=curve(outline,true);
        let mut pb=PathBuilder::new();
        pb.move_to(pts[0][0],pts[0][1]);
        for (i,p) in pts.iter().enumerate(){
            let t=i as f32;
            pb.line_to(p[0]+0.77*(t*0.63).sin()+0.5*(t*1.52).cos(),p[1]+0.83*(t*0.88).cos());
        }
        pb.close();
        let shape=pb.finish().unwrap();
        let mut mask=Mask::new(W,H).unwrap();
        mask.fill_path(&shape,FillRule::Winding,true,Transform::identity());
        let bg=paper.map(rgb);
        let n=TILE_SIZE;
        for ty in 0..=(H as i32/n){for tx in 0..=(W as i32/n){
            let mut tile=vec![0u8;(n*n*4) as usize];
            let src=self.paint.tiles.get(&(tx,ty));
            let mut filled=false;
            for y in 0..n {for x in 0..n {
                let (gx,gy)=((tx*n+x) as u32,(ty*n+y) as u32);
                if gx>=W||gy>=H {continue;}
                let m=mask.data()[(gy*W+gx) as usize];
                if m==0 {continue;}
                let k=((y*n+x)*4) as usize;
                let px=src.map_or(&[0,0,0,0][..],|t|&t[k..k+4]);
                if let Some(base)=bg {
                    let a=px[3] as u32;
                    for (j,b) in [base.r,base.g,base.b].iter().enumerate(){
                        tile[k+j]=((px[j] as u32*a+*b as u32*(255-a)+127)/255) as u8;
                    }
                    tile[k+3]=m;
                }else{
                    tile[k..k+3].copy_from_slice(&px[..3]);
                    tile[k+3]=(px[3] as u16*m as u16/255) as u8;
                }
                filled|=tile[k+3]>0;
            }}
            if filled {self.paint.insert_tile(tx,ty,tile);}else{self.paint.tiles.remove(&(tx,ty));}
        }}
    }
    fn layer(&mut self,name:&str){
        let bitmap=std::mem::replace(&mut self.paint,TiledBitmap::new());
        self.doc.layers.push(DesignNode::new(name,NodeKind::Raster{bitmap}));
    }
    fn stage(&mut self,title:&str,principle:&str)->Result<()>{
        if self.wet {
            self.doc.steps.push(DesignStepBookmark{title:title.into(),principle:principle.into(),width:800,height:600,
                png_base64:STANDARD.encode(export_png(&self.doc,0.5)?)});
        }
        Ok(())
    }
}
fn light(p:&mut Studio){
    // Broken washes, deliberately losing the horizon on the sunlit left.
    p.wash(0xa7c8bc,18,93,98,&[(266,471),(331,335),(454,261),(679,302),(759,395),(955,452)]);
    p.wash(0x568f9b,20,-97,92,&[(199,640),(262,534),(314,452),(407,391),(557,354),(736,399),(916,508),(1056,509)]);
    p.wash(0x498ba4,21,-81,83,&[(485,505),(672,462),(783,431),(883,485),(998,482),(1093,538)]);
    p.wash(0xc1a577,22,-73,94,&[(132,676),(251,645),(490,602),(772,558),(1002,551),(1171,574)]);
    p.wash(0xdca26c,20,-45,92,&[(146,753),(307,703),(505,681),(906,625),(1093,632)]);
    p.wash(0x827051,30,-2,31,&[(787,588),(964,581),(1092,579),(1141,575)]);
    p.wash(0x744543,17,-3,36,&[(153,669),(207,658),(374,635)]);
    p.wash(0x627d91,30,-68,99,&[(253,776),(456,729),(818,694),(1060,664),(1184,687)]);
    p.wash(0x435477,43,-52,89,&[(382,741),(533,731),(741,719),(997,697),(1126,711)]);
    p.wash(0x544467,48,-34,78,&[(318,726),(432,731),(601,722),(797,694),(942,677)]);
    p.wash(0x152f48,68,-27,78,&[(362,719),(446,735),(571,734),(690,719),(816,705)]);
    p.wash(0x232339,74,-12,64,&[(363,718),(457,739),(564,736),(650,724),(723,706)]);
    p.wash(0xb9854c,26,-25,75,&[(212,819),(369,806),(504,793),(578,794)]);
    p.wash(0xe19035,33,-22,75,&[(421,872),(601,847),(848,808),(1100,758)]);
    p.wash(0x586395,46,-48,100,&[(526,862),(678,847),(916,800),(1099,759),(1171,762)]);
    p.wash(0x53526e,66,-32,98,&[(580,840),(735,848),(917,785),(1075,757)]);
    p.wash(0x153143,74,-16,76,&[(584,831),(686,853),(802,818),(922,782),(1045,761)]);
    p.wash(0x342235,73,-14,58,&[(733,781),(836,785),(939,770),(1036,741)]);
    p.wash(0x723936,47,-9,67,&[(560,827),(668,855),(788,828),(914,811)]);
    p.wash(0x976a49,22,-3,21,&[(214,840),(393,823),(481,818)]);
    p.flecks(0x396989,(254,525),89,122,23,5.);
    p.flecks(0x677e84,(1058,530),86,54,19,6.);
    p.flecks(0xbb651d,(998,793),149,47,28,4.);
    p.wash(0x3d2831,74,-17,88,&[(735,758),(820,778),(875,776),(943,760),(1003,735)]);
    p.wash(0x251a2b,75,-8,77,&[(755,760),(815,775),(864,774),(935,754),(977,737)]);
    p.wash(0x4b3437,73,-8,70,&[(574,816),(640,846),(703,853),(764,837),(804,817)]);
    p.layer("01 · 侧光下的桌面与冷投影");
}
const POT:&[Pt]=&[(408,337),(439,328),(515,324),(595,328),(625,339),(621,357),(615,370),(628,396),(682,428),(723,475),(738,527),(733,578),(707,631),(657,689),(635,701),(629,720),(607,731),(532,741),(450,738),(402,725),(395,704),(353,668),(318,615),(298,554),(300,495),(323,451),(357,423),(406,395),(417,374)];
fn porcelain(p:&mut Studio){
    p.wash(0xc5e1db,31,86,86,&[(310,564),(387,624),(544,672),(677,633),(659,534),(628,407)]);
    p.wash(0x6c96a8,40,80,94,&[(545,323),(635,465),(658,551),(601,670),(496,738)]);
    p.wash(0x3e6592,42,72,95,&[(611,371),(705,479),(684,591),(614,687),(498,725),(390,687)]);
    p.wash(0x494779,39,-61,93,&[(718,453),(697,542),(667,611),(584,690),(488,708),(338,652)]);
    p.wash(0x1d5269,44,-33,84,&[(732,485),(716,568),(666,638),(605,688),(519,708),(428,695),(360,655)]);
    p.wash(0xe4ad5b,34,-38,81,&[(279,555),(325,611),(388,666),(468,687),(542,689)]);
    p.wash(0xf5bc29,41,-44,96,&[(575,732),(611,667),(669,625),(720,597)]);
    p.wash(0x28465a,52,-28,84,&[(561,702),(618,667),(689,625),(752,576)]);
    p.wash(0x78a8bc,31,-24,69,&[(314,467),(306,501),(308,561),(319,591)]);
    p.wash(0x779bab,35,-40,95,&[(390,401),(462,383),(566,397),(645,395),(678,435)]);
    p.wash(0x457289,43,-13,86,&[(394,355),(459,365),(568,367),(624,358),(641,346)]);
    p.wash(0x215077,47,-17,78,&[(557,358),(607,366),(626,384),(642,399)]);
    p.wash(0x20334d,55,-12,68,&[(377,702),(435,723),(517,728),(605,719),(653,694)]);
    p.wash(0x203549,65,-7,68,&[(392,720),(460,737),(534,738),(613,729),(643,711)]);
    p.reserve(POT,Some(PAPER));
    p.layer("02 · 白瓷留光与柠檬反光");
}

fn cobalt(p:&mut Studio){
    let lip=&[(407,340),(443,349),(524,353),(596,348),(626,338)];
    for i in 0..4 {
        p.wash(INK,73,7+i,69,&[(430,338),(467,335),(514,334),(577,336),(606,339),(559,342),(481,342),(447,340)]);
        p.wash(BLUE,70,2,52,lip);
    }
    p.wash(INK,75,2,52,&[(414,338),(449,328),(516,324),(586,327),(620,335)]);
    for (i,line) in [vec![(407,350),(443,359),(531,364),(597,357),(626,348)],
        vec![(411,381),(453,391),(516,393),(581,390),(621,379)],
        vec![(388,403),(443,415),(522,419),(600,413),(646,404)],
        vec![(342,428),(404,448),(509,459),(614,453),(682,428)],
        vec![(339,640),(411,675),(517,686),(613,677),(700,633)],
        vec![(387,699),(425,715),(515,722),(600,714),(651,692)]].iter().enumerate(){
        for j in 0..3 {
            p.wash(if j==1{INK}else{BLUE},70,if i%2==0{4}else{2},54,line);
        }
    }
    for i in -8..=8 {
        let t=i as f32/8.;
        let x=517+(145.*t) as i32;
        let y=438-(20.*t*t) as i32;
        p.wash(BLUE,74,-6,56,&[(x-7,y-12),(x,y+8),(x+9,y-11)]);
        p.wash(INK,73,-3,48,&[(x-5,y-11),(x,y+6),(x+6,y-5)]);
        p.wash(BLUE,69,2,56,&[(x+9,y+7)]);
    }
    // Underglaze: calligraphic stems, loose petals and articulated leaves.
    for line in [vec![(393,676),(438,641),(490,611),(520,562),(572,525),(637,500),(683,466)],
        vec![(461,630),(444,587),(413,551),(388,513)],vec![(514,573),(539,534),(530,490)],
        vec![(472,624),(537,611),(591,626),(638,613),(673,567)],
        vec![(309,485),(327,528),(332,593),(377,632),(430,646)],vec![(646,657),(677,606),(711,579),(735,562)]]{
        p.wash(BLUE,75,2,41,&line);
        p.wash(INK,73,-4,63,&line);
    }
    for (x,y,dx,dy) in [(455,608,-64,-26),(443,596,7,-64),(503,591,-6,-60),(508,584,65,-31),(533,535,43,-45),(526,535,-35,-48),(571,526,-1,-49),(603,513,54,8),(637,499,9,-47),(543,615,43,45),(569,624,60,29),(604,623,35,-55),(356,621,46,-5),(345,613,-7,-49),(325,531,19,-44),(329,559,-36,-36),(685,596,19,-62),(677,611,43,-10),(425,650,-50,7)]{
        let mid=(x+dx/2+dy/6,y+dy/2-dx/6);
        p.wash(0x06539a,74,-12,77,&[(x,y),mid,(x+dx,y+dy)]);
        p.wash(INK,75,-8,62,&[(x,y),(mid.0+3,mid.1+3),(x+dx,y+dy)]);
        p.wash(BLUE,74,-4,45,&[(x,y),mid,(x+dx,y+dy)]);
    }
    for (x,y,r) in [(405,516,55),(604,568,44),(684,502,31),(372,577,23),(484,485,17)]{
        for i in 0..9 {
            let a=i as f32*TAU/9.+0.11*p.rand();
            let l=r as f32*(0.79+0.24*p.rand());
            let u=|t:f32,f:f32|(x+(l*t*(a+f).cos()) as i32,y+(l*t*(a+f).sin()*0.85) as i32);
            p.wash(0x105398,74,-(r/4),78,&[u(0.13,0.),u(0.58,0.18),u(1.,0.)]);
            p.wash(BLUE,75,-(r/6),47,&[u(0.15,0.),u(0.77,-0.08),u(0.95,0.04)]);
            p.wash(INK,75,-3,38,&[u(0.21,0.19),u(0.76,0.27),u(1.,0.07),u(0.85,-0.16)]);
            p.wash(INK,75,2,33,&[u(0.22,0.)]);
        }
        p.flecks(INK,(x,y),r/5,r/5,12,2.);
    }
    p.reserve(POT,None);
    p.layer("03 · 钴蓝釉下花与回纹");
}
fn leaf(p:&mut Studio,a:Pt,b:Pt,r:i32,bend:f32,lit:bool){
    let (dx,dy)=((b.0-a.0) as f32,(b.1-a.1) as f32);
    let l=dx.hypot(dy);
    let at=|t:f32,z:f32|{
        let q=((t*3.141593).sin()*bend+z)*r as f32/l;
        (a.0+(dx*t-dy*q) as i32,a.1+(dy*t+dx*q) as i32)
    };
    let spine=[a,at(0.36,0.),at(0.69,0.),b];
    let cols=if lit {[0xb8b520,0x809d18,0x40772d,0x355715]}else{[0x8f9c19,0x467c34,0x005843,0x072f30]};
    for (j,c) in cols.into_iter().enumerate(){
        let s=[0.0,-0.26,0.37,0.47][j];
        let k=[1.0,0.78,0.68,0.41][j];
        p.wash(c,75,-((r as f32*k) as i32),89-j as i32*9,&[a,at(0.32,s),at(0.58,s),at(0.79,s*0.55),b]);
    }
    p.wash(cols[2],74,-(r*3/4),88,&spine);
    p.wash(cols[3],72,-(r/3),54,&[a,at(0.34,0.35),at(0.65,0.58),b]);
    p.wash(cols[1],3,-(r+r/2),100,&spine);
    p.wash(cols[1],3,-(r+r/3),98,&[a,at(0.38,-0.2),at(0.74,0.14),b]);
    for i in 1..5 {
        let t=0.13*i as f32;
        p.wash(cols[3],49,-2,44,&[at(t,0.),at(t+0.09,0.42),at(t+0.23,0.69)]);
    }
    p.wash(0xffed7e,68,-2,22,&spine);
    p.wash(cols[3],75,-2,29,&[at(0.5,0.88),at(0.73,0.61),b]);
}
fn stems(p:&mut Studio){
    for twig in [vec![(544,344),(577,305),(630,268),(707,219),(791,199),(860,161),(938,150)],
        vec![(625,272),(673,258),(797,270),(852,292),(916,296),(968,320)],
        vec![(484,342),(448,309),(386,274),(340,231),(272,211)],
        vec![(507,343),(499,287),(515,229),(500,184),(473,136)],
        vec![(702,221),(718,167),(748,121)]]{
        p.wash(0x9c721a,75,3,54,&twig);
        p.wash(0x303715,75,-4,46,&twig);
        p.wash(0x273021,71,2,36,&twig);
    }
    for (a,b,r,k,lit) in [((504,199),(395,108),29,0.47,true),((515,235),(577,76),29,-0.6,false),
        ((499,289),(392,181),31,0.36,false),((497,285),(607,171),25,0.53,true),
        ((342,233),(247,123),23,0.27,true),((297,218),(143,249),29,0.68,false),
        ((389,276),(217,325),35,0.51,false),((361,251),(303,339),17,-0.67,true),
        ((707,217),(629,111),24,0.36,true),((721,168),(812,66),28,-0.69,false),
        ((783,203),(910,222),27,0.69,false),((853,165),(984,93),19,-0.64,true),
        ((911,154),(1065,211),29,-0.65,false),((670,258),(741,381),32,0.54,false),
        ((746,267),(888,322),24,-0.28,true),((851,291),(985,259),23,-0.55,true),
        ((922,298),(1078,375),34,-0.68,false),((862,291),(915,440),30,0.72,false)]{
        leaf(p,a,b,r,k,lit);
    }
    p.flecks(0x71841e,(886,146),166,62,22,4.);
    p.flecks(0x60812f,(282,239),91,106,20,3.);
    // Let the stems disappear in the dark mouth, just behind the front lip.
    for i in 0..3 {
        p.wash(0x0b223a,74,-5,79,&[(418,339),(463,343+i),(524,345+i),(574,343+i),(613,339)]);
        p.wash(PAPER,74,-3,23,&[(420,343),(455,348),(510,351),(565,349),(612,343)]);
    }
    p.wash(BLUE,75,-2,35,&[(457,351),(525,354),(584,350),(623,341)]);
    p.layer("04 · 折枝，逆光橄榄绿");
}

fn lemon(p:&mut Studio,front:bool){
    let (cx,cy,angle,scale)=if front {(677,764,0.19f32,1.)}else{(897,677,-0.36f32,1.06)};
    let pos=|x:i32,y:i32| (cx+((x as f32*angle.cos()-y as f32*angle.sin())*scale) as i32,
        cy+((x as f32*angle.sin()+y as f32*angle.cos())*scale) as i32);
    let path=|pts:&[Pt]|pts.iter().map(|&(x,y)|pos(x,y)).collect::<Vec<Pt>>();
    let outline=path(&[(-142,0),(-132,-10),(-124,-25),(-109,-42),(-79,-67),(-44,-78),(-15,-85),(24,-83),(66,-73),(98,-52),(119,-29),(126,-13),(141,-3),(143,8),(128,13),(111,40),(91,60),(55,77),(20,84),(-23,86),(-66,76),(-101,54),(-122,30),(-128,15),(-139,9)]);
    let mut w=|c,a,r,s,pts:&[Pt]| p.wash(c,a,r,s,&path(pts));
    w(0xffdd00,72,90,99,&[(-75,18),(-26,8),(55,1),(100,3)]);
    w(0xffe300,75,76,98,&[(-124,23),(-66,23),(0,4),(70,-17),(127,-11)]);
    w(0xffcd00,70,63,88,&[(-116,50),(-28,42),(35,23),(98,9)]);
    w(0xffef00,57,-55,90,&[(-135,-28),(-93,-38),(-15,-43),(70,-55),(114,-46)]);
    w(if front{0xfa9200}else{0xd98803},68,49,97,&[(-86,94),(-12,83),(44,66),(102,24),(130,0)]);
    w(0xdc7500,57,-34,86,&[(-93,63),(-32,78),(36,68),(87,48),(116,11),(141,5)]);
    w(0xaa5312,52,-20,87,&[(-91,65),(-11,85),(49,75),(84,58),(117,27)]);
    w(0xffb700,66,-40,99,&[(-107,-12),(-40,21),(48,28),(85,-5),(99,-57)]);
    w(0xb3a309,54,-23,82,&[(-135,11),(-119,33),(-99,53),(-53,69)]);
    w(0x879415,72,-14,87,&[(-144,4),(-125,0),(-112,6),(-99,18)]);
    w(0xbb7e03,60,-8,47,&[(102,-24),(123,-6),(141,4)]);
    w(0xe18700,67,-8,73,&[(115,24),(128,10),(144,8)]);
    w(0xffed21,72,-40,100,&[(-116,-36),(-53,-39),(13,-43),(77,-32)]);
    w(0xfffd99,71,-25,96,&[(-109,-29),(-66,-55),(-27,-59),(37,-55)]);
    if !front {
        w(0x915716,62,-43,89,&[(-140,-26),(-111,1),(-96,44),(-32,93)]);
        w(0x716426,62,-32,83,&[(-142,-3),(-117,20),(-76,74),(-21,87)]);
    }
    // Broad, nearly clear rewetting passes: mix existing pigment rather than add another dark band.
    for i in 0..4 {
        w(0xffdd39,2,100,100,&[(-91,-6+i*4),(-27,9),(44,7),(103,-5+i)]);
    }
    w(0x743d04,74,-4,47,&[(122,10),(134,10),(142,4)]);
    w(0x765000,72,-3,35,&[(-143,3),(-127,5),(-121,-3)]);
    p.flecks(0xd97b07,pos(63,36),49,29,80,1.5);
    p.flecks(0xdc8c04,pos(-36,43),69,26,40,1.);
    p.flecks(0xfffcb8,pos(-39,-43),47,17,34,2.5);
    p.reserve(&outline,Some(0xfffaba));
    p.layer(if front {"06 · 近果，藤黄与橙红"}else{"05 · 远果，湿碰湿与暗部"});
}
fn finish(p:&mut Studio){
    leaf(p,(547,731),(350,789),33,0.69,false);
    leaf(p,(536,731),(400,727),21,0.56,true);
    let (x,y)=(546,739);
    {
        p.wash(0x674329,74,4,64,&[(x-20,y-16),(x-9,y-10),(x,y)]);
        p.wash(0x342918,75,-4,49,&[(x-21,y-16),(x-9,y-11),(x,y),(x+10,y+2)]);
        for i in -1..=1 {
            p.wash(0x43520e,74,-5,60,&[(x-7,y-7),(x+3,y+i*6),(x+11,y+i*13)]);
        }
    }
    for (x,y) in [(622,702),(851,643)]{
        for j in 0..2 {
            p.wash(0xfffef4,75,-5,42,&[(x-20,y+6),(x-7,y-1+j),(x+7,y-3),(x+12,y-1)]);
            p.wash(PAPER,75,-3,36,&[(x+15,y-5),(x+23,y-4),(x+27,y-6)]);
            p.flecks(0xfffffc,(x,y),26,12,18,3.);
        }
    }
    p.wash(0xffffff,75,-6,60,&[(329,504),(336,478),(349,467),(357,464)]);
    p.wash(0xffffff,75,-4,58,&[(336,500),(340,484),(357,470)]);
    p.wash(PAPER,72,-3,43,&[(365,456),(375,449),(390,445)]);
    p.wash(0x073259,72,-2,32,&[(620,370),(629,394),(678,425),(710,456)]);
    p.wash(0x073259,69,-2,23,&[(735,497),(738,533),(732,577),(712,624)]);
    p.wash(0x183051,65,-3,63,&[(303,580),(323,626),(357,673),(392,701)]);
    p.flecks(0xa67021,(459,814),75,27,13,3.);
    p.layer("07 · 叶蒂、果皮碎光与收笔");
}
fn paint(wet:bool)->Result<Studio>{
    let mut doc=DesignDocument::blank(ArtboardPreset::Slide1280);
    doc.artboard.width=W as f32;
    doc.artboard.height=H as f32;
    doc.artboard.background=rgb(0xfaf7ed);
    doc.artboard.name="青花与柠檬".into();
    doc.paper_grain=0.45;
    let mut p=Studio{doc,paint:TiledBitmap::new(),wet,seed:307,count:0,
        tip:PressureProfile::new(vec![[0.,0.12],[0.19,0.76],[0.42,1.],[0.62,0.94],[0.83,0.55],[1.,0.05]])?};
    light(&mut p);
    p.stage("落影","先用冷灰把白瓷、柠檬和桌面联系起来，向左留出亮面。")?;
    porcelain(&mut p);
    p.stage("塑瓷","右下边缘留暖黄反光，不把白瓷的暗面简单涂灰。")?;
    cobalt(&mut p);
    p.stage("写青花","用弧形钴蓝纹带交代圆度，浓淡两色写折枝花。")?;
    stems(&mut p);
    p.stage("折枝","叶背用青绿，顺光的一面用偏黄的橄榄绿。")?;
    lemon(&mut p,false);
    lemon(&mut p,true);
    finish(&mut p);
    p.stage("点醒","柠檬由明黄过渡到橙褐，最后在果皮和瓷釉上分别点碎光与长光。")?;
    Ok(p)
}
fn main()->Result<()>{
    let dir=std::env::args().nth(1).expect("output directory");
    let dir=Path::new(&dir);
    fs::create_dir_all(dir)?;
    let mut p=paint(true)?;
    p.doc.source_script=Some(SourceScript{language:"rs".into(),path:Some("office/crates/design-server/examples/lemon_wash.rs".into()),
        run_command:Some("cargo run --manifest-path office/Cargo.toml -p rust-design --example lemon_wash -- artwork/lemon-wash".into()),
        code:include_str!("lemon_wash.rs").into(),note:"青花与柠檬 · 水彩试画".into()});
    let data=save_qdesign(&p.doc)?;
    let reloaded=load_qdesign(&data)?;
    let img=export_png(&reloaded,1.)?;
    anyhow::ensure!(img==export_png(&p.doc,1.)?,"document roundtrip mismatch");
    fs::write(dir.join("cobalt-lemon.qdesign"),data)?;
    fs::write(dir.join("cobalt-lemon.png"),&img)?;
    println!("{} strokes, {} layers, {} steps, {} x {}, PNG identical after reload",p.count,p.doc.layers.len(),p.doc.steps.len(),W,H);
    let dry=paint(false)?;
    let dry_img=export_png(&dry.doc,1.)?;
    anyhow::ensure!(dry.count==p.count && dry_img!=img,"invalid control");
    fs::write(dir.join("dry.png"),dry_img)?;
    println!("Control wet_mix=0: {} strokes",dry.count);
    Ok(())
}
