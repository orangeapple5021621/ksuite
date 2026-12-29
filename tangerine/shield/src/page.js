// Runs before anything of the page. `style` is what to hide right away, `searches` are rules that need more
// than a style, and `more` tells what else to hide once certain classes and ids turn up; without it nobody
// has to look for them. Pages may replace what they find in `window`, so everything is taken from it now.
(function (style, searches, more) {
    'use strict';
    const { document, location, CSSStyleSheet, Document, Element, MutationObserver, RegExp, Set, XPathResult } = window;
    const { getComputedStyle, requestAnimationFrame, setTimeout } = window;

    const sheet = new CSSStyleSheet();
    const { get, set } = Object.getOwnPropertyDescriptor(Document.prototype, 'adoptedStyleSheets');
    const without = list => [...list].filter(one => one !== sheet);
    // Pages set this list for themselves and would drop our sheet from it.
    const adopt = () => {
        set.call(document, [...get.call(document), sheet]);
        Object.defineProperty(Document.prototype, 'adoptedStyleSheets', {
            configurable: true,
            enumerable: true,
            get,
            set(list) { set.call(this, this === document ? [...without(list), sheet] : list); },
        });
    };
    let look = '';
    const add = rules => {
        if (!rules) { return; }
        if (!look) { adopt(); }
        look += rules;
        sheet.replaceSync(look);
    };
    add(style);

    // Classes and ids, each asked about once.
    const seen = new Set();
    const gather = (element, classes, ids) => {
        const { id } = element;
        if (typeof id === 'string' && id && !seen.has('#' + id)) {
            seen.add('#' + id);
            ids.push(id);
        }
        for (const name of element.classList ?? []) {
            if (!seen.has(name)) {
                seen.add(name);
                classes.push(name);
            }
        }
    };
    const ask = roots => {
        const [classes, ids] = [[], []];
        for (const root of roots) {
            gather(root, classes, ids);
            for (const element of root.querySelectorAll('[class],[id]')) { gather(element, classes, ids); }
        }
        if (classes.length || ids.length) { add(more(classes, ids)); }
    };

    const pattern = text => {
        const regex = /^\/(.+)\/([a-z]*)$/s.exec(text);
        if (regex) {
            const [search, flags] = [regex[1], regex[2]];
            return new RegExp(search, flags);
        }
        return new RegExp(text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
    };
    const unquoted = text => text.replace(/^(["'])(.*)\1$/s, '$2');
    const styled = pseudo => argument => {
        const colon = argument.indexOf(':');
        const [name, value] = [argument.slice(0, colon).trim(), pattern(argument.slice(colon + 1).trim())];
        return element => (value.test(getComputedStyle(element, pseudo).getPropertyValue(name)) ? [element] : []);
    };

    // Every step turns an element into those that the next step goes on with.
    const steps = {
        'css-selector': selector => (element, first) => {
            if (first) { return element.querySelectorAll(selector); }
            const parent = element.parentElement;
            const place = parent && [...parent.children].indexOf(element) + 1;
            return parent ? parent.querySelectorAll(`:scope > :nth-child(${place})${selector}`) : [];
        },
        'has-text': argument => {
            const text = pattern(argument);
            return element => (text.test(element.textContent) ? [element] : []);
        },
        'matches-attr': argument => {
            const at = argument.indexOf('=');
            const [name, value] = (at < 0 ? [argument] : [argument.slice(0, at), argument.slice(at + 1)]).map(part => pattern(unquoted(part)));
            return element => ([...element.attributes].some(one => name.test(one.name) && (!value || value.test(one.value))) ? [element] : []);
        },
        'matches-css': styled(null),
        'matches-css-before': styled('::before'),
        'matches-css-after': styled('::after'),
        'matches-path': argument => {
            const path = pattern(argument);
            return element => (path.test(location.pathname + location.search) ? [element] : []);
        },
        'min-text-length': argument => element => (element.textContent.length >= Number(argument) ? [element] : []),
        'upward': argument => {
            const levels = Number(argument);
            return element => {
                let up = element.parentElement;
                if (levels > 0) {
                    for (let level = 1; level < levels; level++) { up = up?.parentElement; }
                } else {
                    up = up?.closest(argument);
                }
                return up ? [up] : [];
            };
        },
        'xpath': argument => element => {
            const found = document.evaluate(argument, element, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
            return Array.from({ length: found.snapshotLength }, (_, at) => found.snapshotItem(at)).filter(one => one instanceof Element);
        },
    };
    const word = 'k' + Math.random().toString(36).slice(2, 10);
    let hiding = false;
    const actions = {
        'remove': () => element => element.remove(),
        'remove-attr': name => element => element.removeAttribute(name),
        'remove-class': name => element => element.classList.remove(name),
        'style': rules => {
            const mark = 'k' + Math.random().toString(36).slice(2, 10);
            add(`[${mark}]{${rules}}\n`);
            return element => element.setAttribute(mark, '');
        },
    };
    const hide = element => {
        if (!hiding) {
            hiding = true;
            add(`[${word}]{display:none!important}\n`);
        }
        element.setAttribute(word, '');
    };

    const rules = [];
    for (const { selector, action } of searches) {
        try {
            const path = selector.map(({ type, arg }) => steps[type](arg));
            // A path that starts with a test is about the whole page.
            const start = selector[0].type === 'css-selector' || selector[0].type === 'xpath';
            rules.push({ path: start ? path : [steps['css-selector']('*'), ...path], act: action ? actions[action.type](action.arg) : hide });
        } catch { }
    }
    const search = () => {
        for (const { path, act } of rules) {
            try {
                let found = [document];
                path.forEach((step, at) => found = new Set([...found].flatMap(element => [...step(element, at === 0)])));
                found.forEach(act);
            } catch { }
        }
    };

    if (!more && !rules.length) { return; }

    const once = (wait, work) => {
        let waiting = false;
        return () => {
            if (waiting) { return; }
            waiting = true;
            wait(() => {
                waiting = false;
                work();
            });
        };
    };
    let fresh = new Set();
    // A page in the background gets no frames, but it does get timers.
    const next = work => (document.hidden ? setTimeout(work, 200) : requestAnimationFrame(work));
    const askSoon = once(next, () => {
        const roots = [...fresh].filter(one => one.isConnected);
        fresh = new Set();
        ask(roots);
    });
    const searchSoon = once(work => setTimeout(work, 120), search);
    new MutationObserver(changes => {
        for (const { type, target, addedNodes } of changes) {
            if (type === 'attributes') { fresh.add(target); }
            for (const node of addedNodes) {
                if (node.nodeType === 1) { fresh.add(node); }
            }
        }
        if (more && fresh.size) { askSoon(); }
        if (rules.length) { searchSoon(); }
    }).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'id'] });
})
