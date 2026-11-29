<script setup lang="ts">
import { useAppInfo } from './useAppInfo';

const { info, error } = useAppInfo();
</script>

<template>
  <main>
    <h1>Nakama</h1>
    <p v-if="info" data-test="app-info">{{ info.name }} {{ info.version }}</p>
    <p v-else-if="error" role="alert">{{ error }}</p>
  </main>
</template>
