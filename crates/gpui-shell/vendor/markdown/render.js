(async () => {
  const input = JSON.parse(document.getElementById('source').textContent);
  const stage = document.getElementById('stage');
  const result = document.getElementById('result');
  const output = [];
  for (const [index, item] of input.entries.entries()) {
    let svg;
    try {
      if (item.kind === 'Mermaid') {
        if (!window.mermaid) throw Error('Mermaid unavailable');
        window.mermaid.initialize({
          startOnLoad: false, securityLevel: 'strict',
          theme: input.dark ? 'dark' : 'default',
          maxTextSize: 12000, maxEdges: 180,
          htmlLabels: false, flowchart: { htmlLabels: false },
          suppressErrorRendering: true,
        });
        const graphic = await window.mermaid.render('diagram-' + index, item.text);
        stage.innerHTML = graphic.svg;
        svg = stage.querySelector('svg');
      } else {
        if (!window.MathJax?.startup?.promise) throw Error('MathJax unavailable');
        await window.MathJax.startup.promise;
        const node = window.MathJax.tex2svg(item.text, { display: item.kind === 'DisplayMath' });
        if (node.querySelector('[data-mml-node="merror"]')) throw Error('Invalid TeX');
        stage.replaceChildren(node);
        svg = node.querySelector('svg');
        svg.setAttribute('color', input.foreground);
      }
      if (!svg) throw Error('Missing SVG');
      const {width, height} = svg.getBoundingClientRect();
      if (width < 1 || height < 1 || width > 4096 || height > 4096) throw Error('Invalid SVG size');
      svg.removeAttribute('style');
      svg.setAttribute('width', Math.ceil(width));
      svg.setAttribute('height', Math.ceil(height));
      svg.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
      svg.querySelectorAll('foreignObject, script, image').forEach(node => node.remove());
      const serialized = new XMLSerializer().serializeToString(svg);
      if (serialized.length > 200000) throw Error('SVG too large');
      const bytes = new TextEncoder().encode(serialized);
      let ascii = '';
      for (const byte of bytes) ascii += String.fromCharCode(byte);
      output.push(btoa(ascii));
    } catch (_) {
      output.push(null);
    } finally {
      stage.replaceChildren();
    }
  }
  result.textContent = JSON.stringify(output);
  result.setAttribute('data-ready', 'true');
})().catch(() => {});
