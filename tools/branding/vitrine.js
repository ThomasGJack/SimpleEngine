// Images de la page GitHub : bannières (français, anglais), aperçu de partage et boutons.
// Usage, depuis la racine du dépôt : node tools/branding/vitrine.js
// Fond : docs/images/vitrine/fond.jpg, une capture du moteur (demos/lac-de-montagne).
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '../..');
const out = path.join(root, 'docs/images/vitrine');
const data = (file, type) =>
  `data:${type};base64,${fs.readFileSync(path.join(root, file)).toString('base64')}`;
const logo = data('assets/branding/svg/logo_horizontal.svg', 'image/svg+xml');
const background = data('docs/images/vitrine/fond.jpg', 'image/jpeg');
const css = `
@font-face{font-family:Chakra;font-weight:700;src:url(${data('assets/branding/police/ChakraPetch-Bold.ttf', 'font/ttf')})}
@font-face{font-family:Chakra;font-weight:500;src:url(${data('assets/branding/police/ChakraPetch-Medium.ttf', 'font/ttf')})}
*{box-sizing:border-box;margin:0}body{font-family:Chakra}`;

const banner = (w, h, scale, tagline, detail) => `<style>${css}
body{width:${w}px;height:${h}px;position:relative;overflow:hidden;color:#fff;
  background:linear-gradient(90deg,#0d0e11f2 0%,#0d0e11cc 36%,#0d0e1100 72%),url(${background}) right center/cover}
div{position:absolute;left:${72 * scale}px;top:50%;transform:translateY(-50%)}
img{width:${560 * scale}px;display:block;margin-bottom:${34 * scale}px}
b{display:block;font-size:${40 * scale}px;line-height:1.2}
p{font-weight:500;font-size:${25 * scale}px;color:#c9cace;margin-top:${14 * scale}px}
i{position:absolute;left:0;right:0;bottom:0;height:${5 * scale}px;background:#f08a3c}
</style><div><img src="${logo}"><b>${tagline}</b><p>${detail}</p></div><i></i>`;

const button = (text, main) => `<style>${css}body{display:inline-block}
span{display:block;height:44px;line-height:${main ? 44 : 41}px;padding:0 24px;border-radius:8px;
  font-weight:700;font-size:18px;white-space:nowrap;
  ${main ? 'background:#f08a3c;color:#18191c' : 'background:#26282d;color:#f1f1f3;border:1.5px solid #4a4d55'}}
</style><span>${text}</span>`;

const fr = ['Le moteur de jeu pour tous', '2D et 3D, libre et gratuit, écrit en Rust'];
const en = ['The game engine for everyone', '2D and 3D, free and open source, written in Rust'];
const pictures = [
  ['banniere.jpg', banner(1600, 640, 1.1, ...fr), 1600, 640],
  ['banniere-en.jpg', banner(1600, 640, 1.1, ...en), 1600, 640],
  ['apercu-social.jpg', banner(1280, 640, 1, ...fr), 1280, 640],
];
const buttons = [
  ['bouton-telecharger.png', button('Télécharger', true)],
  ['bouton-documentation.png', button('Documentation', false)],
  ['bouton-site.png', button('Site officiel', false)],
  ['bouton-discord.png', button('Discord', false)],
  ['bouton-telecharger-en.png', button('Download', true)],
  ['bouton-site-en.png', button('Website', false)],
];

(async () => {
  const browser = await chromium.launch();
  const flat = await browser.newPage();
  for (const [name, html, width, height] of pictures) {
    await flat.setViewportSize({ width, height });
    await flat.setContent(html);
    await flat.evaluate(() => document.fonts.ready);
    await flat.screenshot({ path: path.join(out, name), type: 'jpeg', quality: 88 });
  }
  const sharp = await browser.newPage({ deviceScaleFactor: 2 });
  for (const [name, html] of buttons) {
    await sharp.setContent(html);
    await sharp.evaluate(() => document.fonts.ready);
    await sharp.locator('span').screenshot({ path: path.join(out, name), omitBackground: true });
  }
  await browser.close();
})();
