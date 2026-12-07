// Minimal WebGPU ambient declarations for tinyNeDO TypeScript compilation under strict DOM libs.
interface GPUAdapter {
  readonly features: ReadonlySet<string>;
  requestDevice(descriptor?: { requiredFeatures?: string[] }): Promise<GPUDevice>;
}
interface GPUQueue {
  writeBuffer(buffer: GPUBuffer, bufferOffset: number, data: BufferSource, dataOffset?: number, size?: number): void;
  submit(commandBuffers: GPUCommandBuffer[]): void;
  onSubmittedWorkDone(): Promise<void>;
}
interface GPUBuffer {
  readonly size: number;
  mapAsync(mode: number, offset?: number, size?: number): Promise<void>;
  getMappedRange(offset?: number, size?: number): ArrayBuffer;
  unmap(): void;
  destroy(): void;
}
interface GPUShaderModule {}
interface GPUBindGroupLayout {}
interface GPUBindGroup {}
interface GPUPipelineLayout {}
interface GPUComputePipeline {
  getBindGroupLayout(index: number): GPUBindGroupLayout;
}
interface GPUComputePassEncoder {
  setPipeline(pipeline: GPUComputePipeline): void;
  setBindGroup(index: number, bindGroup: GPUBindGroup): void;
  dispatchWorkgroups(workgroupCountX: number, workgroupCountY?: number, workgroupCountZ?: number): void;
  dispatchWorkgroupsIndirect(indirectBuffer: GPUBuffer, indirectOffset: number): void;
  end(): void;
}
interface GPUCommandBuffer {}
interface GPUCommandEncoder {
  beginComputePass(descriptor?: unknown): GPUComputePassEncoder;
  copyBufferToBuffer(source: GPUBuffer, sourceOffset: number, destination: GPUBuffer, destinationOffset: number, size: number): void;
  clearBuffer(buffer: GPUBuffer, offset?: number, size?: number): void;
  finish(): GPUCommandBuffer;
}
interface GPUDevice {
  readonly features: ReadonlySet<string>;
  readonly queue: GPUQueue;
  createBuffer(descriptor: { size: number; usage: number; mappedAtCreation?: boolean; label?: string }): GPUBuffer;
  createShaderModule(descriptor: { code: string; label?: string }): GPUShaderModule;
  createBindGroupLayout(descriptor: unknown): GPUBindGroupLayout;
  createBindGroup(descriptor: unknown): GPUBindGroup;
  createPipelineLayout(descriptor: unknown): GPUPipelineLayout;
  createComputePipeline(descriptor: unknown): GPUComputePipeline;
  createCommandEncoder(descriptor?: unknown): GPUCommandEncoder;
}
interface GPU {
  requestAdapter(options?: unknown): Promise<GPUAdapter | null>;
}
declare const GPUBufferUsage: {
  readonly MAP_READ: number;
  readonly MAP_WRITE: number;
  readonly COPY_SRC: number;
  readonly COPY_DST: number;
  readonly INDEX: number;
  readonly VERTEX: number;
  readonly UNIFORM: number;
  readonly STORAGE: number;
  readonly INDIRECT: number;
  readonly QUERY_RESOLVE: number;
};
declare const GPUMapMode: {
  readonly READ: number;
  readonly WRITE: number;
};
interface Navigator {
  readonly gpu?: GPU;
}
