# Tenório Fotografias (`tenorio.fot.br`)

Front-end 100% estático e minimalista da **Tenório Fotografias**, preparado para hospedagem no **GitHub Pages** com domínio próprio (`CNAME`) e futura integração via JWT/CORS com o back-end **Svitanok 2.0** (`svitanok.espectroipe.com.br`).

## Estrutura

```text
tenorio.fot.br/
├── index.html
├── CNAME
├── AGENTS.md
├── README.md
├── .gitignore
└── assets/
    ├── css/
    │   └── style.css
    ├── js/
    │   └── main.js
    └── img/
        ├── retratos.svg
        └── pre-wedding.svg
```

## Pré-visualização Local

Não há dependências nem etapa de build. Para visualizar localmente com um servidor HTTP simples:

```powershell
python -m http.server 8080
```

Depois acesse `http://localhost:8080` no navegador.

## Como Personalizar

- **Contatos públicos e integrações:** Edite o objeto `SITE_CONFIG` no topo de `assets/js/main.js` (`whatsapp`, `instagramHandle`, `instagramUrl`, `email`, `svitanokApiBase`).
- **Fotografias da galeria (`4:3`):** Substitua `assets/img/retratos.svg` e `assets/img/pre-wedding.svg` pelas fotos finais em `.jpg`/`.webp` (ex.: `1200x900`) e atualize os caminhos `src` em `index.html`.

## Publicação no GitHub Pages

1. Nas configurações do repositório no GitHub, altere a visibilidade para **Public** (caso ainda esteja privado).
2. Acesse **Settings → Pages**.
3. Em **Build and deployment**, selecione **Deploy from a branch**, escolha a branch `main` e a pasta `/ (root)`, e salve.
4. Confirme que o domínio customizado `tenorio.fot.br` está apontado pelo arquivo `CNAME`.
