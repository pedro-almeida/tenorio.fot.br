<!--
Mozok trilingual headers:
pt-BR: Pacote jurídico interno da issue #135 — rascunho, não publicar e não enviar sem aprovação do Pedro.
en: Internal legal review package for issue #135 — draft, do not publish or send without Pedro's approval.
he: חבילת סקירה משפטית פנימית לגיליון 135 — טיוטה, לא לפרסם ולא לשלוח ללא אישור פדרו.
-->

# Pacote jurídico interno — issue #135

> **Status em 2026-12-31: RASCUNHO INTERNO.**
> Não publicar, não enviar a terceiros, não fazer merge e não fazer deploy
> a partir desta fatia sem decisão expressa do Pedro. Este pacote apenas
> organiza a revisão; ele não é parecer jurídico e não registra aprovação.
> A issue #135 continua bloqueando o lançamento público.
>
> **Atenção:** o repositório é público e o GitHub Pages serve a raiz da
> `main`. Não incluir aqui dados pessoais, dados de clientes, credenciais
> nem conteúdo sigiloso. Antes de qualquer merge, decidir se este arquivo
> deve sair da árvore publicada, como já ocorreu com rascunhos internos
> anteriores (ver `scripts/test-public-leak-guard.mjs`).

## 1. Objetivo

Permitir que o advogado revise o checklist jurídico e que o Pedro aprove o
texto exato do aviso de desenvolvimento antes de qualquer publicação.

Critérios de aceite da issue #135:

- [ ] Parecer do advogado registrado (seção 5).
- [ ] Texto literal do aviso aprovado pelo Pedro (seção 4).
- [ ] Publicação idêntica ao texto aprovado, conferida caractere a caractere.
- [ ] Lançamento público bloqueado até os itens acima estarem concluídos.

## 2. Inventário para revisão

Páginas e superfícies existentes na `main` nesta data:

- `index.html` — página principal, pacotes e chamadas de contato;
- `privacidade.html` — aviso de privacidade;
- `termos.html` — termos de uso;
- registro de consentimento de imagem e portfólio protegido por consentimento;
- formulários e fluxos de contato, orçamento e agendamento (padrão desligado);
- integrações previstas ou presentes: assinatura eletrônica, pagamento,
  agenda, mensageiro, acessibilidade (VLibras) e assistente de IA;
- política atual de não usar rastreadores nem cookies de terceiros sem
  consentimento prévio.

## 3. Checklist para o advogado

- [ ] LGPD: papéis de controlador/operador, bases legais por finalidade,
      direitos do titular, retenção e eliminação, canal de atendimento.
- [ ] Subprocessadores e transferência internacional nas integrações citadas.
- [ ] Direito de imagem: autorização de adultos, crianças e adolescentes,
      revogação e limites de uso em portfólio e redes sociais.
- [ ] CDC e oferta: pacotes, preços, prazos, cancelamento, remarcação,
      reembolso e direito de arrependimento quando aplicável.
- [ ] Contrato de prestação de serviços e assinatura eletrônica.
- [ ] Pagamento: condições, parcelamento, taxas e comprovantes.
- [ ] Acessibilidade e transparência sobre uso de IA.
- [ ] Cookies e rastreadores: manter o padrão sem rastreamento ou definir
      consentimento prévio válido antes de ativar qualquer ferramenta.
- [ ] Aviso de desenvolvimento: validar o texto candidato da seção 4.

## 4. Aviso de desenvolvimento — texto candidato

Texto **proposto**, ainda **não aprovado** e **não publicado**:

> Site em desenvolvimento: o conteúdo, os pacotes e as condições aqui
> apresentados podem mudar sem aviso prévio e só valem após a confirmação
> formal da Tenório Fotografias.

Registro de aprovação (preencher somente após decisão do Pedro):

- [ ] Pedro aprovou o texto literal acima, sem alterações.
- Data da aprovação: _pendente_
- Alterações pedidas pelo advogado: _pendente_
- Texto final aprovado, copiado literalmente: _pendente_

Regra de publicação: só publicar o texto final aprovado, idêntico ao
registrado acima; qualquer alteração de redação exige nova aprovação.

## 5. Registro do parecer

- Advogado responsável: _pendente_
- Data do parecer: _pendente_
- Conclusão (aprovado / aprovado com ressalvas / não aprovado): _pendente_
- Ressalvas e providências: _pendente_
- Local do parecer completo (fora deste repositório público): _pendente_

## 6. Fora do escopo desta fatia

- Publicar o aviso ou qualquer página nova.
- Enviar este pacote ao advogado ou a qualquer terceiro.
- Fazer merge desta branch ou deploy do site.
- Alterar preços, pacotes, termos, privacidade ou fluxos de contato.
- Ativar rastreadores, cookies de terceiros ou integrações desligadas.
