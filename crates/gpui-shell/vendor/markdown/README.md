# Markdown rendering bundles

- Mermaid 11.12.2, npm package mermaid, dist/mermaid.min.js, MIT.
- MathJax 3.2.2, npm package mathjax, es5/tex-svg.js, Apache-2.0.

The bundled files are copied unmodified from the corresponding npm releases.
They run locally in a separate headless Edge profile with a page content
security policy. The application converts bounded SVG output to PNG before
displaying it in GPUI. Neither diagrams nor formulas require a network request.
