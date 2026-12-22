<!--
[PT-BR]: Operação da reserva com contrato Autentique existente e sinal InfinitePay de 50 por cento, gates desligados.
[EN-GB]: Booking operation with existing Autentique contract and 50 percent InfinitePay deposit, gates disabled.
[AI-CTX]:
@llm-context: Operations guide at docs/reserva-contrato-sinal.md.
@llm-invariant: No real charge or signature before Pedro controlled test and explicit deploy approval.
@llm-security: Tokens and keys only in server environment, never in chat or git.
-->

# Reserva, contrato e sinal

Decisões de Pedro em 2026-12-22: InfinitePay, sinal de 50% do pacote e texto do contrato já existente no Autentique. Nenhuma cláusula nova é gerada pelo site.

## Gates, todos desligados por padrão

- `ORDERS_PUBLIC_ENABLED=false`
- `CONTRACT_SIGNATURE_ENABLED=false`
- `DEPOSIT_PAYMENT_ENABLED=false`
- `ORDER_NOTIFICATIONS_ENABLED=false`

## Ligar o Autentique no servidor

1. Pedro gera o token de API na conta Autentique dele e coloca somente no ambiente do servidor como `AUTENTIQUE_TOKEN`. Nunca mandar no chat nem salvar no Git.
2. Pedro exporta o PDF do modelo de contrato já existente e coloca no servidor fora do repositório. O caminho vai em `AUTENTIQUE_CONTRACT_PDF_PATH`.
3. Opcional: `AUTENTIQUE_TEMPLATE_ID` guarda a referência do modelo para auditoria. O adaptador atual cria o documento pela API GraphQL oficial com o PDF existente, signatário por e-mail e ação `SIGN`, sem alterar o texto.
4. Pedro configura o webhook do Autentique para `POST /api/webhooks/autentique` no domínio do backend e coloca o segredo somente no servidor como `AUTENTIQUE_WEBHOOK_SECRET`. O servidor valida `X-Autentique-Signature` em HMAC-SHA256, ignora evento repetido e confirma por consulta GraphQL ao documento antes de marcar assinado.
5. Para teste controlado, `AUTENTIQUE_SANDBOX=true` cria documento sandbox. Só ligar `CONTRACT_SIGNATURE_ENABLED=true` depois do teste de Pedro.

Fonte oficial conferida em 2026-12-22: https://ajuda.autentique.com.br/pt-BR/articles/10393079-api-e-make

## Ligar a InfinitePay no servidor

1. Pedro coloca a identificação e a chave da InfinitePay somente no ambiente do servidor. Nunca mandar no chat nem salvar no Git.
2. O sinal é exatamente 50% do total do catálogo, Pix ou cartão conforme a escolha. O restante é os outros 50%.
3. Webhook da InfinitePay nunca confirma sozinho. O servidor precisa consultar `payment_check`, conferir pedido, valor do sinal e estado pago. Valor divergente não confirma.
4. Só ligar `DEPOSIT_PAYMENT_ENABLED=true` depois de teste controlado aprovado por Pedro. O adaptador de cobrança ainda precisa da chave real para validar o checkout da conta dele.

## Ordem segura de teste hoje

1. Deploy aprovado por Pedro com todos os gates desligados.
2. Ligar só `ORDERS_PUBLIC_ENABLED=true` e criar pedido sintético de Pedro.
3. Ligar Autentique em sandbox e assinar como Pedro.
4. Confirmar webhook assinado e consulta de documento assinado.
5. Ligar InfinitePay em teste controlado aprovado, pagar o sinal e conferir `payment_check`.
6. Só então abrir para cliente real, com aprovação explícita de Pedro.

Reserva só vira confirmada depois de contrato assinado e sinal confirmado no servidor. Autorização de imagem é SIM ou NÃO obrigatória, sem pré-marcação, e NÃO não impede o ensaio.
