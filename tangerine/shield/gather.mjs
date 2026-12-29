// node --permission --allow-fs-read=FOLDER gather.mjs FOLDER > scripts.txt
//
// Puts the helper scripts of uBlock Origin (GPL-3.0, https://github.com/gorhill/uBlock) into one file that
// the shield can look things up in. FOLDER is an unpacked release of its source. Every line holds a name,
// its other names and the script the way the `adblock` crate wants it.

import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const source = resolve(process.argv[2], 'src');
const load = file => import(pathToFileURL(join(source, file)));
const base64 = content => Buffer.from(content).toString('base64');
const TRUSTED = 1;

const TYPES = {
    css: 'text/css', gif: 'image/gif', html: 'text/html', js: 'application/javascript', json: 'application/json',
    mp3: 'audio/mp3', mp4: 'video/mp4', png: 'image/png', txt: 'text/plain', xml: 'text/xml',
};

const names = other => (other === undefined ? [] : [other].flat());

function put(resource) {
    const { name, aliases } = resource;
    process.stdout.write(`${[name, ...aliases].join(' ')}\t${JSON.stringify(resource)}\n`);
}

const { builtinScriptlets } = await load('js/resources/scriptlets.js');
for (const { name, aliases, fn, dependencies, requiresTrust } of builtinScriptlets) {
    put({
        name,
        aliases: names(aliases),
        kind: { mime: name.endsWith('.fn') ? 'fn/javascript' : 'application/javascript' },
        content: base64(fn.toString()),
        dependencies: names(dependencies),
        ...(requiresTrust ? { permission: TRUSTED } : {}),
    });
}

const { default: redirects } = await load('js/redirect-resources.js');
for (const [name, { alias, params }] of redirects) {
    const type = TYPES[name.split('.').pop()] ?? (name.startsWith('empty') ? 'text/plain' : undefined);
    if (type === undefined || params) { continue; }
    put({ name, aliases: names(alias), kind: { mime: type }, content: base64(readFileSync(join(source, 'web_accessible_resources', name))) });
}
