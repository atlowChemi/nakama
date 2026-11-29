// Oxlint's type checker (tsrs) does not read `.vue` files, so without this it reports every
// `import X from './X.vue'` as a missing module. Here a component takes any props; `vue-tsc --build`
// resolves the real component files first and never uses this declaration, so it still checks
// props and templates exactly.
declare module '*.vue' {
  import type { DefineComponent } from 'vue';

  const component: DefineComponent<Record<string, unknown>>;
  export default component;
}
