// Draws the pictures of the installers. Run after a change, and commit the result:
//   node packaging/art/make.cjs      needs Playwright
const { chromium } = require('playwright');
const fs = require('fs'), path = require('path');
const root = path.join(__dirname, '../..');
const data = (file, type) => `data:${type};base64,${fs.readFileSync(path.join(root, file)).toString('base64')}`;
const font = `@font-face{font-family:Heebo;font-weight:100 900;src:url(${data('docs/heebo.woff2', 'font/woff2')})}*{box-sizing:border-box;margin:0}body{font-family:Heebo}`;

// The window that opens with the Mac's disk image. The two icons are put on top of it by dmgbuild.
const disk = note => `<style>${font}
  body{width:660px;height:430px;background:#f4f1ec;color:#1c1b1a;text-align:center;position:relative}
  h1{padding-top:44px;font-size:29px;font-weight:700;letter-spacing:-.022em;line-height:1.1}
  svg{position:absolute;left:290px;top:176px}
  p{position:absolute;inset:auto 40px 25px;font-size:14px;line-height:1.5;color:#5f5a53}b{color:#1c1b1a;font-weight:600}</style>
  <h1>Drag Beam to Applications</h1>
  <svg width="80" height="48" fill="none" stroke="#2f78ee" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 24h68M54 6l19 18-19 18"/></svg>
  <p>${note}</p>`;

// The side of the Windows installer: the laptop from Beam's page, with Beam on its screen.
const side = () => {
  const W = 656, H = 1408, x0 = 1120, w = 1090, k = W / w;
  const q = [[.37451, .15448], [.62549, .15448], [.62621, .53464], [.37379, .53464]].map(([x, y]) => [x * 3300 - x0, y * 1450]);
  return `<style>${font}
    body{width:${W}px;height:${H}px;overflow:hidden;position:relative;background:#262321}
    .scene{position:absolute;left:0;bottom:0;width:${w}px;height:1450px;transform-origin:0 100%;transform:scale(${k});background:url(${data('docs/desk.webp', 'image/webp')}) -${x0}px 0/3300px 1450px;-webkit-mask:linear-gradient(#0000,#000 190px)}
    .screen{position:absolute;left:0;top:0;width:1200px;height:800px;transform-origin:0 0}
    .icon{position:absolute;left:50%;top:92px;width:210px;margin-left:-105px}</style>
    <div class="scene"><img class="screen" src="${data('docs/i-win-en.webp', 'image/webp')}"></div>
    <img class="icon" src="${data('assets/beam-512.png', 'image/png')}">
    <script>{const Q=${JSON.stringify(q)},w=1200,h=800,[[a,b],[c,d],[e,f],[g,i]]=Q,x1=c-e,x2=g-e,y1=d-f,y2=i-f,sx=a-c+e-g,sy=b-d+f-i,D=x1*y2-x2*y1,G=(sx*y2-x2*sy)/D,K=(x1*sy-sx*y1)/D;
    document.querySelector('.screen').style.transform='matrix3d('+[(c-a+G*c)/w,(d-b+G*d)/w,0,G/w,(g-a+K*g)/h,(i-b+K*i)/h,0,K/h,0,0,1,0,a,b,0,1]+')'}</script>`;
};

(async () => {
  const browser = await chromium.launch();
  const draw = async (html, width, height, scale, file) => {
    const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale });
    await page.setContent(html);
    await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map(i => i.decode())]));
    await page.screenshot({ path: path.join(root, file) });
    await page.close();
  };
  const notes = { signed: 'Then open it from Applications.', unsigned: '<b>The first time you open it</b>, the Mac says it can’t check who made Beam. Click Done, then<br>open <b>System Settings, Privacy &amp; Security</b>, scroll down and click <b>Open Anyway</b>.' };
  for (const [name, note] of Object.entries(notes)) for (const scale of [1, 2])
    await draw(disk(note), 660, 430, scale, `packaging/macos/dmg/${name}${scale === 2 ? '@2x' : ''}.png`);
  await draw(side(), 656, 1408, 1, 'packaging/windows/art/side.png');
  await browser.close();
})();
