// Adds the page "SIPHON" to every project.
export default function ({ pluginHelpers }) {
  pluginHelpers.addRoute({
    scope: 'project',
    route: { path: '', component: () => pluginHelpers.iframeComponent(({ route }) => ({ src: `index.html?projectId=${route.params.projectId}` })) },
    menu: { title: 'SIPHON', icon: 'mdi-email-alert-outline' },
  });
}
