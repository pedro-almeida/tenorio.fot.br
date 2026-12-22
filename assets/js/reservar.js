/*
[PT-BR]: Lógica da página de reserva com resumo do sinal de 50 por cento e envio seguro para a API configurada.
[EN-GB]: Booking page logic with 50 percent deposit summary and safe submit to the configured API.
[AI-CTX]:
@llm-context: Booking page script at assets/js/reservar.js.
@llm-invariant: Server catalog price is authoritative; browser summary is only a preview.
@llm-security: No tracker, no innerHTML, no secret, no client data sent anywhere except the booking API.
*/
const prices = {
  'pacote-essencial': { pix: 29990, card: 32990 },
  'pacote-completo': { pix: 39990, card: 43990 },
  'pacote-premium': { pix: 49990, card: 54990 }
};
const form = document.querySelector('#reserva-form');
const summary = document.querySelector('#resumo');
const status = document.querySelector('#estado');
const brl = (cents) => (cents / 100).toLocaleString('pt-BR', { style: 'currency', currency: 'BRL' });
function updateSummary() {
  const data = new FormData(form);
  const total = prices[data.get('package_id')][data.get('payment_method')];
  const deposit = Math.ceil(total / 2);
  summary.textContent = `Total ${brl(total)}. Sinal de 50%: ${brl(deposit)}. Restante: ${brl(total - deposit)}.`;
}
form.addEventListener('change', updateSummary);
updateSummary();
form.addEventListener('submit', async (event) => {
  event.preventDefault();
  const data = new FormData(form);
  const payload = Object.fromEntries(data.entries());
  payload.is_adult = data.get('is_adult') === 'on';
  payload.terms_accepted = data.get('terms_accepted') === 'on';
  payload.image_authorization = data.get('image_authorization') === 'true';
  payload.participants = [];
  if (!payload.notes) delete payload.notes;
  status.textContent = 'Enviando com segurança...';
  try {
    const response = await fetch('/api/publico/reservas', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(payload)
    });
    const result = await response.json();
    if (!response.ok) throw new Error(result.error || 'Reserva ainda não está aberta.');
    status.textContent = 'Pedido criado. O próximo passo é assinar o contrato.';
  } catch (error) {
    status.textContent = error.message;
  }
});
