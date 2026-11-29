// For oxlint's type checker (tsrs) only. tsrs does not read `.vue` files, so without this it reports
// every `import X from './X.vue'` as a missing module; here a component takes any props, and an
// import of a file that does not exist passes too. `pnpm check` runs vue-tsc on
// tsconfig.check.json, which leaves this file out, so vue-tsc checks every `.vue` import, its props
// and its template exactly.
//
// Delete this once tsrs type-checks Vue files for oxlint through TypeScript 7.1 content mappers
// (https://github.com/oxc-project/tsrs/issues/876).
declare module '*.vue' {
  import type { DefineComponent } from 'vue';

  const component: DefineComponent<Record<string, unknown>>;
  export default component;
}
