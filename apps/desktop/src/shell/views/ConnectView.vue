<script setup lang="ts">
import ConnectScreen from '../../screens/connect/ConnectScreen.vue';
import { useShell } from '../context';

const { navigation, connected } = useShell();
</script>

<template>
  <ConnectScreen @cancel="navigation.home()" @connected="connected" @busy="navigation.setBusy" />
</template>
