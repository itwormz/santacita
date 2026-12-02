import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {runInNewContext} from 'node:vm';

const script = readFileSync(new URL('../crates/ceh-browser/src/interaction/selection-step.js', import.meta.url), 'utf8');

function page(labels = ['CNP Centro', 'CNP Norte'], values = ['1', '2']) {
  const events = [];
  const form = {};
  const visible = {isConnected: true, getBoundingClientRect: () => ({width: 10, height: 10})};
  const options = ['', ...labels].map((text, i) => ({
    text, value: i ? values[i - 1] : '', selected: i === 0, parentElement: {tagName: 'SELECT'},
  }));
  const select = {
    ...visible, tagName: 'SELECT', isConnected: true, form, options,
    set value(value) {
      const firstMatch = options.find(option => option.value === value);
      for (const option of options) option.selected = option === firstMatch;
    },
    get selectedOptions() { return options.filter(option => option.selected); },
    dispatchEvent: event => events.push(event.type),
  };
  const submit = {...visible, tagName: 'BUTTON', innerText: 'Siguiente', form};
  const run = runInNewContext(script, {
    document: {querySelectorAll: selector => selector.includes('#idSede') ? [select] : [submit]},
    getComputedStyle: () => ({visibility: 'visible'}),
    Event: class { constructor(type) { this.type = type; } },
  });
  return {run, select, submit, events};
}

const vote = {office: true, labels: ['CNP Norte'], officeOptions: ['CNP Centro', 'CNP Norte']};

test('a remote vote selects only the matching office and only then exposes Continue', () => {
  const {run, select, submit, events} = page();
  assert.equal(run({...vote, operation: 'submit'}), 'refused');
  assert.equal(run({...vote, operation: 'select'}), 'changed');
  assert.equal(select.selectedOptions[0].text, 'CNP Norte');
  assert.deepEqual(events, ['input', 'change']);
  assert.equal(run({...vote, operation: 'submit'}), submit);
  select.options.reverse();
  assert.equal(run({...vote, operation: 'submit'}), 'refused');
});

test('a changed list, duplicate option value or different manual choice prevents remote selection', () => {
  for (const model of [page(['CNP Norte']), page(['CNP Sur', 'CNP Norte']), page(undefined, ['1', '1'])]) {
    assert.equal(model.run({...vote, operation: 'select'}), 'refused');
    assert.deepEqual(model.events, []);
  }
  const manual = page();
  manual.select.value = '1';
  assert.equal(manual.run({...vote, operation: 'select'}), 'refused');
  assert.equal(manual.select.selectedOptions[0].text, 'CNP Centro');
  assert.deepEqual(manual.events, []);
});
