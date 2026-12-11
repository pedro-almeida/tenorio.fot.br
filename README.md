# Tenório Fotografia (`tenorio.fot.br`) — Modelo B

Front-end 100% estático (HTML5, CSS3 e JavaScript vanilla, sem build step) preparado para **GitHub Pages**, seguindo a direção **Modelo B claro minimalista** com identidade visual preto e branco, fonte **Chakra Petch** e galeria automática controlada por registro de consentimento em contrato.

## Estrutura

```text
tenorio.fot.br/
├── index.html
├── README.md
├── AGENTS.md
├── scripts/
│   └── check-consent.mjs
└── assets/
    ├── css/
    │   └── style.css
    ├── data/
    │   └── consent-registry.json
    ├── fonts/
    │   ├── ChakraPetch-Regular.ttf
    │   └── ChakraPetch-Bold.ttf
    ├── img/
    │   ├── favicon.png
    │   ├── logo-tenorio.webp
    │   └── portfolio/
    │       └── *.webp
    └── js/
        ├── consent-registry.js
        └── main.js
```

## Como ver a prévia localmente

Sem dependências nem etapa de build. No diretório do repositório:

```bash
git checkout antigravity/site-modelo-b
python3 -m http.server 8080
```

Depois abra `http://localhost:8080` no navegador.

## Galeria automática por registro de consentimento

Nenhuma fotografia entra no portfólio sem registro explícito de aceite de marketing em contrato (`marketingConsent: true`, `contractSigned: true`, `containsMinor: false` e fora da lista de bloqueio).

- **Registro:** `assets/data/consent-registry.json` e `assets/js/consent-registry.js`
- **Validação automática:** execute `node scripts/check-consent.mjs` para garantir que 100% dos arquivos em `assets/img/portfolio/` possuem consentimento válido e que fotos sem aceite, crianças ou clientes bloqueados são rejeitados automaticamente.
- **Padrão de títulos:** sempre simples e humano (`serviço · cidade`), sem títulos genéricos ou poéticos.

## Back-end futuro na VPS (orçamento) e fallback WhatsApp

Todas as configurações públicas ficam em `SITE_CONFIG` no topo de `assets/js/main.js`:

- Enquanto `SITE_CONFIG.quoteEndpoint` estiver vazio (`""`), o formulário valida os campos obrigatórios e abre o WhatsApp com a mensagem pronta (além do botão **Copiar mensagem**).
- Quando o endpoint da VPS estiver publicado (ex.: `https://api.tenorio.fot.br/orcamento` ou `https://svitanok.espectroipe.com.br/api/orcamentos`), basta preencher `SITE_CONFIG.quoteEndpoint`. Caso a VPS fique indisponível ou exceda o timeout de 6s, o formulário cai automaticamente para o WhatsApp para o cliente não ficar sem resposta.
