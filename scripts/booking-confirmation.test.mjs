import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {runInNewContext} from 'node:vm';

const script = readFileSync(new URL('../crates/ceh-browser/src/observation/booking-confirmation.js', import.meta.url), 'utf8');
const ICP = 'https://icp.administracionelectronica.gob.es';

function read(text, pathname = '/icpplus/acGrabarCita', origin = ICP) {
  return runInNewContext(script, {location: {origin, pathname}, document: {body: {innerText: text}}})();
}

// The layout of the real page after “Confirmar”, with made-up data.
const confirmed = [
  '-Tasa modelo 790 codigo 012: 16,08€ primera tarjeta temporal',
  'Nº de Justificante de cita:\t7C2E19BA',
  'DATOS DEL PRESENTADOR',
  'DNI/NIE Presentador\tX0000000T',
  'DATOS DE LA CITA',
  'Día de la cita\t01/01/2027',
].join('\n');

test('the number is read from the confirmation page', () => {
  assert.equal(read(confirmed), '7C2E19BA');
  assert.equal(read('N° de Justificante de cita: 7C2E19BA'), '7C2E19BA');
  assert.equal(read('No de justificante de cita\n7C2E-19BA\nDATOS'), '7C2E-19BA');
});

test('nothing is taken without a number next to the label', () => {
  assert.equal(read('Nº de Justificante de cita:\nDATOS DEL PRESENTADOR'), null);
  assert.equal(read('Nº de Justificante de cita: pendiente 12345'), null);
  assert.equal(read('DATOS DE LA CITA\nDía de la cita\t01/01/2027'), null);
});

test('only the ICP site is read, under any folder of its provinces', () => {
  assert.equal(read(confirmed, '/icpplus/acGrabarCita', 'https://example.com'), null);
  assert.equal(read(confirmed, '/icpplustiem/acGrabarCita'), '7C2E19BA');
  assert.equal(read(confirmed, '/icpco/acGrabarCita'), '7C2E19BA');
});
