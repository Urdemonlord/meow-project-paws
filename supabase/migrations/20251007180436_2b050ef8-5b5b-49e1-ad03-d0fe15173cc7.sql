-- Create enum for team member roles
CREATE TYPE public.team_role AS ENUM ('developer', 'designer', 'project_manager', 'member');

-- Update project_members table to use the new role enum
ALTER TABLE public.project_members DROP COLUMN role;
ALTER TABLE public.project_members ADD COLUMN role public.team_role NOT NULL DEFAULT 'member';

-- Add start_date to projects table for timeline
ALTER TABLE public.projects ADD COLUMN start_date date;

-- Create project_notes table for progress updates
CREATE TABLE public.project_notes (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  project_id uuid NOT NULL REFERENCES public.projects(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
  title text NOT NULL,
  content text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT timezone('utc', now()),
  updated_at timestamptz NOT NULL DEFAULT timezone('utc', now())
);

-- Enable RLS on project_notes
ALTER TABLE public.project_notes ENABLE ROW LEVEL SECURITY;

-- Create RLS policies for project_notes
CREATE POLICY "Project members can view notes"
ON public.project_notes
FOR SELECT
USING (public.is_project_member(auth.uid(), project_id));

CREATE POLICY "Project members can create notes"
ON public.project_notes
FOR INSERT
WITH CHECK (
  auth.uid() = user_id AND
  public.is_project_member(auth.uid(), project_id)
);

CREATE POLICY "Users can update their own notes"
ON public.project_notes
FOR UPDATE
USING (auth.uid() = user_id);

CREATE POLICY "Users can delete their own notes"
ON public.project_notes
FOR DELETE
USING (auth.uid() = user_id);

-- Create trigger for auto-updating updated_at on project_notes
CREATE TRIGGER update_project_notes_updated_at
BEFORE UPDATE ON public.project_notes
FOR EACH ROW
EXECUTE FUNCTION public.update_updated_at_column();

-- Create project_assets table for file uploads
CREATE TABLE public.project_assets (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  project_id uuid NOT NULL REFERENCES public.projects(id) ON DELETE CASCADE,
  user_id uuid NOT NULL REFERENCES auth.users(id) ON DELETE CASCADE,
  file_name text NOT NULL,
  file_path text NOT NULL,
  file_type text NOT NULL,
  file_size integer NOT NULL,
  description text,
  created_at timestamptz NOT NULL DEFAULT timezone('utc', now())
);

-- Enable RLS on project_assets
ALTER TABLE public.project_assets ENABLE ROW LEVEL SECURITY;

-- Create RLS policies for project_assets
CREATE POLICY "Project members can view assets"
ON public.project_assets
FOR SELECT
USING (public.is_project_member(auth.uid(), project_id));

CREATE POLICY "Project members can upload assets"
ON public.project_assets
FOR INSERT
WITH CHECK (
  auth.uid() = user_id AND
  public.is_project_member(auth.uid(), project_id)
);

CREATE POLICY "Users can delete their own assets"
ON public.project_assets
FOR DELETE
USING (auth.uid() = user_id);

-- Create storage bucket for project assets
INSERT INTO storage.buckets (id, name, public)
VALUES ('project-assets', 'project-assets', false);

-- Create storage policies for project assets
CREATE POLICY "Project members can view assets"
ON storage.objects
FOR SELECT
USING (
  bucket_id = 'project-assets' AND
  EXISTS (
    SELECT 1 FROM project_assets pa
    WHERE pa.file_path = name AND
    public.is_project_member(auth.uid(), pa.project_id)
  )
);

CREATE POLICY "Authenticated users can upload project assets"
ON storage.objects
FOR INSERT
WITH CHECK (
  bucket_id = 'project-assets' AND
  auth.role() = 'authenticated'
);

CREATE POLICY "Users can delete their own uploaded assets"
ON storage.objects
FOR DELETE
USING (
  bucket_id = 'project-assets' AND
  auth.uid()::text = (storage.foldername(name))[1]
);