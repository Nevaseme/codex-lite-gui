// Executed in WebView2's isolated client world. Page content is always data.
(action, selector, value) => {
    const visible = e => e && e.isConnected && e.getClientRects().length &&
        e.checkVisibility({checkOpacity: true, checkVisibilityCSS: true}) &&
        !e.closest('[inert],[aria-hidden=true]');
    const clean = s => (s || '').slice(0, 300).replace(/\s+/g, ' ').trim().slice(0, 88);
    const editable = 'textarea,input:not([type]),input[type=text],input[type=search]';
    const buttons = 'a[href],button,input[type=submit],[role=button],input[type=checkbox],input[type=radio]';
    const controls = buttons + ',' + editable + ',select,input[type=file]';
    const allowedLink = e => {
        if (!e.matches('a')) return true;
        try {
            const u = new URL(e.href);
            return !e.hasAttribute('download') && (!e.target || e.target === '_self') &&
                /^https?:$/.test(u.protocol) && !u.username && !u.password && u.origin === location.origin;
        } catch { return false; }
    };
    function label(e) {
        return clean(e.getAttribute('aria-label') || e.labels?.[0]?.innerText ||
            e.placeholder || (e.matches(buttons) ? e.innerText : '') || e.title || e.name || e.id);
    }
    function identity(e, name = label(e)) {
        return [e.tagName, e.type, name, e.href || '', e.id, e.name].join('\n');
    }
    const state = globalThis.__liteHandles ??= {items: new Map(), revision: 0};
    function inView(e) {
        for (let i = 0; i < 5 && e; i++) {
            const win = e.ownerDocument.defaultView;
            if (!visible(e) || !win) return false;
            const r = e.getBoundingClientRect();
            if (!r.width || !r.height || r.bottom <= 0 || r.top >= win.innerHeight ||
                r.right <= 0 || r.left >= win.innerWidth) return false;
            if (win === window) return true;
            if (win.location.origin !== location.origin) return false;
            e = win.frameElement;
        }
        return false;
    }
    // Only reachable, visible same-origin documents. Open shadow roots share
    // the containing document's origin. Bound work on deeply nested pages.
    function* roots() {
        const pending = [document];
        let scanned = 0;
        for (let i = 0; i < pending.length; i++) {
            const root = pending[i];
            yield root;
            if (pending.length >= 24) continue;
            for (const f of root.querySelectorAll('iframe,frame')) {
                if (++scanned > 2048 || pending.length >= 24) break;
                try {
                    const d = f.contentDocument;
                    if (d && d.location.origin === location.origin && inView(f)) pending.push(d);
                } catch {} // Includes sandboxed and cross-origin frames.
            }
            const walker = document.createTreeWalker(root,NodeFilter.SHOW_ELEMENT);
            let e;
            while (pending.length < 24 && ++scanned <= 2048 && (e=walker.nextNode())) {
                if (e.shadowRoot && inView(e)) pending.push(e.shadowRoot);
            }
        }
    }
    function pageText(needle, wait) {
        const pieces = [];
        let size = 0;
        for (const root of roots()) {
            if (root.nodeType !== Node.DOCUMENT_NODE) continue;
            const text = root.body?.innerText ?? '';
            if (needle) {
                const i = text.indexOf(needle);
                if (i >= 0) return text.slice(Math.max(0, i-140), i+needle.length+250);
            } else {
                pieces.push(text.slice(0,12000-size));
                size += text.length;
                if (size >= 12000) break;
            }
        }
        return needle ? (wait ? '' : 'No matching visible text') :
            document.title.slice(0,512) + '\n' + pieces.join('\n');
    }
    if (action === 'read') return pageText(value,false);
    const submitText = doc => clean(doc.title) + '\n' + (doc.body?.innerText ?? '').slice(0, 1400);
    if (action === 'submit_result') return submitText(document);
    if (action === 'wait') return pageText(value,true);
    function inspect(needle='', diff=false) {
        const items = new Map();
        // Keep refs only if this is the same connected DOM, in the same order.
        let reuse = diff && state.full && !!state.lines;
        const prefix = '@' + (state.revision + 1) + '.';
        const lines = [clean(document.title), 'scroll ' + Math.round(scrollY) + '/' +
            Math.max(0, document.documentElement.scrollHeight - innerHeight)];
        let size = 0, scanned = 0;
        scan: for (const root of roots()) for (const e of root.querySelectorAll(controls)) {
            if (++scanned > 512 || size >= 2300 || items.size >= 40) {
                lines.push('… use find or read_page'); break scan;
            }
            if (e.matches(':disabled,[aria-disabled=true]') || !allowedLink(e) || !inView(e)) continue;
            const name = label(e);
            if (needle && !name.toLowerCase().includes(needle)) continue;
            const id = prefix + (items.size + 1);
            const type = e.matches('a') ? 'link' : e.matches('button,[role=button],input[type=submit]') ? 'button' : e.type;
            let line = id + ' ' + type + ' ' + name;
            if (/^(checkbox|radio)$/.test(type)) line += e.checked ? ' [x]' : ' [ ]';
            if (e.matches('select')) {
                line += ' [option ' + (e.selectedIndex + 1) + ']';
                for (let i = 0; i < Math.min(8,e.options.length); i++) line += ' | ' + clean(e.options[i].label);
            }
            if (size + line.length > 3000) { lines.push('…'); break scan; }
            if (e.type === 'file') line += ' [' + e.files.length + ' selected]';
            lines.push(line);
            size += line.length;
            const key = identity(e, name);
            const old = reuse && state.items.get('@' + state.revision + '.' + (items.size + 1));
            if (!old || old[0].deref() !== e || old[1] !== key) reuse = false;
            items.set(id, [new WeakRef(e), key]);
        }
        if (reuse && items.size === state.items.size && lines.length === state.lines.length) {
            const changed = [];
            for (let i=0; i<lines.length; i++) {
                if (i>=2 && lines[i].startsWith(prefix)) lines[i] = '@' + state.revision + '.' + lines[i].slice(prefix.length);
                if (lines[i] !== state.lines[i]) changed.push(lines[i]);
            }
            state.lines = lines;
            return changed.length ? 'changed\n' + changed.join('\n') : 'controls unchanged';
        }
        state.items = items;
        state.revision++;
        state.lines = lines;
        state.full = !needle;
        return lines.join('\n');
    }
    if (action === 'inspect') return inspect();
    if (action === 'changes') return inspect('',true);
    if (action === 'find') return inspect(value.toLowerCase());
    if (action === 'scroll') {
        if (!['up','down','top','bottom'].includes(value)) throw Error('Bad direction');
        const y = value === 'top' ? 0 : value === 'bottom' ? document.documentElement.scrollHeight :
            scrollY + (value === 'up' ? -1 : 1) * innerHeight * .85;
        window.scrollTo({top:y,behavior:'instant'});
        return inspect();
    }
    function resolve(selector) {
        let e;
        if (selector.startsWith('@')) {
            const ref = state.items.get(selector);
            e = ref?.[0].deref();
            if (!e || !inView(e) || identity(e) !== ref[1]) throw Error('Expired target');
        } else {
            const matches = document.querySelectorAll(selector);
            if (matches.length !== 1) throw Error('Use a unique selector');
            e = matches[0];
        }
        if (!visible(e) || e.matches(':disabled,[aria-disabled=true]')) throw Error('Target unavailable');
        return e;
    }
    function safeButton(b) {
        if (!b.matches('button,[role=button],input[type=submit]') || b.matches('a,[download]')) return false;
        if (!b.form || b.type !== 'submit') return true;
        const target = b.formTarget || b.form.target || b.ownerDocument.querySelector('base')?.target;
        const action = b.hasAttribute('formaction') ? b.formAction : b.form.action;
        return (!target || target === '_self') && new URL(action, b.ownerDocument.baseURI).origin === location.origin;
    }
    const e = resolve(selector);
    if (action === 'choose_file') {
        if (!selector.startsWith('@') || !e.matches('input[type=file]') || e.ownerDocument !== document ||
            e.hasAttribute('webkitdirectory') || !inView(e)) throw Error('Choose a visible file input');
        e.showPicker();
        return 'File picker opened for the user. Do not submit until the user confirms.';
    }
    if (action === 'hover') {
        const r=e.getBoundingClientRect();
        const init={bubbles:true,composed:true,clientX:r.x+r.width/2,clientY:r.y+r.height/2};
        for (const type of ['pointerover','mouseover','mouseenter','mousemove']) {
            e.dispatchEvent(type === 'pointerover' ? new PointerEvent(type,init) :
                new MouseEvent(type,{...init,bubbles:type!=='mouseenter'}));
        }
        return 'Hover events sent';
    }
    if (action === 'click' && e.matches(buttons) && allowedLink(e) &&
        (!e.matches('button,input[type=submit]') || safeButton(e))) {
        e.click();
        return 'Clicked';
    }
    if ((action === 'type' || action === 'fill_submit') && e.matches(editable) && ['text','search','textarea'].includes(e.type) &&
        !e.readOnly && !/password|one-time-code|cc-/.test(e.autocomplete)) {
        const [text, button] = action === 'type' ? [value] : JSON.parse(value);
        const submit = button == null ? null : resolve(button);
        if (submit && (submit.ownerDocument !== e.ownerDocument || !safeButton(submit) || (e.form && e.form !== submit.form))) {
            throw Error('Choose a submit button on this form');
        }
        const key = submit && identity(submit);
        e.value = text;
        e.dispatchEvent(new Event('input', {bubbles:true}));
        e.dispatchEvent(new Event('change', {bubbles:true}));
        if (!submit) return 'Entered text';
        // Page event handlers can swap or retarget either element.
        if (resolve(button) !== submit || resolve(selector) !== e || e.value !== text ||
            key !== identity(submit) || !safeButton(submit) || (e.form && e.form !== submit.form)) {
            throw Error('Form changed after typing. Inspect before submitting.');
        }
        const before = submitText(e.ownerDocument);
        submit.click();
        const current = submitText(e.ownerDocument);
        // A native form navigates only after this script returns. Never replay
        // the click when waiting for the resulting document.
        if (before === current && e.ownerDocument === document) return 'pending\n' + before;
        return 'Clicked once. Page text:\n' + current;
    }
    if (action === 'select' && e.matches('select:not([multiple])')) {
        const choices = Array.from(e.options).filter(o => o.label === value && !o.matches(':disabled'));
        if (choices.length !== 1) throw Error('Use a unique option label');
        e.selectedIndex = choices[0].index;
        e.dispatchEvent(new Event('input', {bubbles:true}));
        e.dispatchEvent(new Event('change', {bubbles:true}));
        return 'Selected';
    }
    throw Error('Unsupported control');
}
