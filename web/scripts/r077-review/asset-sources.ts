export type SourceEntry = {
  path: string;
  sceneSha256: string;
  instances: number;
  materialBindings?: number;
  resources: { path: string; sha256: string }[];
};

export function assetSources(entries: SourceEntry[]) {
  const panel = document.querySelector<HTMLDialogElement>('#sources')!;
  const choice = panel.querySelector<HTMLSelectElement>('#source-choice')!;
  const groups = new Map<string, HTMLOptGroupElement>();
  for (const [i, source] of entries.entries()) {
    const [, release, ...files] = source.path.split('/');
    const key = release ?? source.path;
    let group = groups.get(key);
    if (!group) {
      group = document.createElement('optgroup');
      group.label = key;
      choice.append(group);
      groups.set(key, group);
    }
    const label = files.filter(part => part !== 'scenes').join(' / ');
    group.append(new Option(label || source.path, String(i)));
  }
  function showSource() {
    const entry = entries[Number(choice.value)];
    if (!entry) return;
    panel.querySelector('#source-path')!.textContent = entry.path;
    panel.querySelector('#source-digest')!.textContent = entry.sceneSha256;
    panel.querySelector('#source-uses')!.textContent = entry.materialBindings
      ? 'Surface material on ' + entry.materialBindings + (entry.materialBindings === 1 ? ' mesh' : ' meshes')
      : entry.instances.toLocaleString() + (entry.instances === 1 ? ' model placement' : ' model placements');
    const resources = entry.resources.map(resource => {
      const row = document.createElement('li');
      row.textContent = resource.path;
      row.title = resource.sha256;
      return row;
    });
    panel.querySelector('#source-resources')!.replaceChildren(...resources);
  }
  choice.onchange = showSource;
  document.querySelector<HTMLButtonElement>('#open-sources')!.onclick = () => {
    showSource();
    panel.showModal();
  };
}
