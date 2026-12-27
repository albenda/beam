// Puts a line of text above the test's pictures, at the sizes the App Store asks for:
//   node ios/store-shots.cjs <folder with shots-*> <folder for the result>
const { chromium } = require('playwright');
const fs = require('fs'), path = require('path');

const [, , from, to] = process.argv;
const words = {
  en: {
    '1-nearby': ['Your computer,<br>right here', 'Windows, Mac and Linux'],
    '6-asking': ['Pick it, tap,<br>sent', 'Photos, files, folders and links'],
    '3-request': ['Same digits?<br>It’s really them', 'Encrypted from device to device'],
    '4-received': ['Works both<br>ways', 'From the computer to your pocket'],
    '2-settings': ['No account.<br>No cloud.', 'Files go straight across your own network'],
  },
  he: {
    '1-nearby': ['המחשב שלכם,<br>ממש כאן', 'Windows, Mac ו־Linux'],
    '6-asking': ['בוחרים, מקישים,<br>נשלח', 'תמונות, קבצים, תיקיות וקישורים'],
    '3-request': ['אותן ספרות?<br>זה באמת הם', 'מוצפן ממכשיר למכשיר'],
    '4-received': ['עובד בשני<br>הכיוונים', 'מהמחשב ישר לכיס'],
    '2-settings': ['בלי חשבון.<br>בלי ענן.', 'הקבצים עוברים ישר ברשת שלכם'],
  },
};
const sizes = { iphone: { w: 1320, h: 2868, title: 138, sub: 56, top: 150, shot: 985, round: 136, edge: 20 }, ipad: { w: 2064, h: 2752, title: 150, sub: 62, top: 140, shot: 1530, round: 62, edge: 34 } };
const font = fs.readFileSync(path.join(__dirname, '../docs/heebo.woff2')).toString('base64');

(async () => {
  const browser = await chromium.launch();
  for (const [device, s] of Object.entries(sizes)) for (const lang of ['en', 'he']) {
    const folder = path.join(from, `shots-${device}-${lang}`), out = path.join(to, device, lang);
    if (!fs.existsSync(folder)) continue;
    fs.mkdirSync(out, { recursive: true });
    const page = await browser.newPage({ viewport: { width: s.w, height: s.h } });
    let n = 0;
    for (const [name, [title, sub]] of Object.entries(words[lang])) {
      const png = fs.readFileSync(path.join(folder, name + '.png')).toString('base64');
      await page.setContent(`<html lang="${lang}" dir="${lang === 'he' ? 'rtl' : 'ltr'}"><style>
        @font-face{font-family:Heebo;font-weight:100 900;src:url(data:font/woff2;base64,${font})}
        body{margin:0;height:${s.h}px;overflow:hidden;background:#121214;color:#f5f5f7;font-family:Heebo;text-align:center}
        h1{margin:${s.top}px 60px 0;font-size:${s.title}px;line-height:1.04;font-weight:700;letter-spacing:-.022em}
        p{margin:34px 60px ${s.top * .62}px;font-size:${s.sub}px;color:#a9a9b0}
        img{display:block;width:${s.shot}px;margin:0 auto;border-radius:${s.round}px;box-shadow:0 0 0 ${s.edge}px #050506,0 0 0 ${s.edge + 4}px #48484e}
        </style><h1>${title}</h1><p>${sub}</p><img src="data:image/png;base64,${png}"></html>`);
      await page.evaluate(() => Promise.all([document.fonts.ready, document.querySelector('img').decode()]));
      await page.screenshot({ path: path.join(out, `${++n}-${name.slice(2)}.png`) });
    }
    await page.close();
  }
  await browser.close();
})();
