import type { District } from './district';

export function conversations(district: District) {
  const panel = document.querySelector<HTMLElement>('#conversation')!;
  const speaker = document.querySelector<HTMLElement>('#speaker')!;
  const reply = document.querySelector<HTMLElement>('#reply')!;
  const action = document.querySelector<HTMLButtonElement>('#action')!;
  const note = document.querySelector<HTMLElement>('#note')!;
  const steward = district.residents.find(p => p.role === 'Steward')?.name;
  let survey: 'available' | 'started' | 'measured' | 'reported' = 'available';
  function show(view: string) {
    const person = district.residents.find(p => p.id === view);
    panel.hidden = !person && view !== 'chamber';
    action.hidden = true;
    if (panel.hidden) return;
    function offer(label: string, take: () => void) {
      action.hidden = false;
      action.textContent = label;
      action.onclick = take;
    }
    speaker.textContent = person ? person.name + ' · ' + person.role : 'Chamber survey';
    reply.textContent = '';
    if (person) {
      offer('Talk to ' + person.name, () => {
        reply.textContent = person.dialogue;
        action.hidden = true;
        if (person.role !== 'Steward') return;
        if (survey === 'available') {
          reply.textContent += ' We need a headroom reading from the passage. Can you take one?';
          offer('Take the cave survey', () => {
            survey = 'started';
            note.textContent = 'Field note · Measure the passage from inside the cave.';
            action.hidden = true;
          });
        } else if (survey === 'measured') {
          offer('Hand over the field note', () => {
            survey = 'reported';
            reply.textContent = 'Thank you. I’ll enter the clearance in the hall’s survey book.';
            note.textContent = 'Cave survey complete.';
            action.hidden = true;
          });
        }
      });
    } else {
      reply.textContent = 'The low passage opens into a wider chamber.';
      if (survey === 'started') offer('Record passage headroom', () => {
        survey = 'measured';
        note.textContent = 'Field note · Minimum centreline headroom ' + district.cave.minHeadroomMetres.toFixed(2) + ' m. Return to ' + steward + '.';
        action.hidden = true;
      });
    }
  }
  return show;
}
