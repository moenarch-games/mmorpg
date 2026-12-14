import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

// The studio owns the workbench; R077 supplies only its catalog and presentation.
export async function buildAuthor(config) {
  const { buildAuthor: buildStudioAuthor } = await import(pathToFileURL(join(config.studio, 'src', 'author.mjs')).href);
  return buildStudioAuthor({
    editor: config.editor,
    catalog: join(import.meta.dir, 'studio-catalog.ts'),
    project: {
      title: 'r077 regional workflow', graphLabel: 'Regional workflow graph',
      catalogName: 'r077', saveName: 'r077.workflow.json',
      hostedHint: 'Select a node to edit its settings, then bake the district.',
      offlineHint: 'Select a node to edit its settings. Save the workflow to bake it in the local r077 studio.',
      restored: 'Restored completed regional candidate.', building: 'Baking and verifying the regional candidate…',
      built: 'Verified regional candidate built.', buildFailed: 'The regional bake failed. Review the run events.',
      buildAction: 'Bake district', buildingAction: 'Baking…', viewerAction: 'Open regional viewer',
      offlineAction: 'Download offline district',
    },
  });
}
